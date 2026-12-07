// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_gen::{GenerateError, PrivateSourcesRefusal, expected_files};
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath};
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use crate::facts::TestResult;
use crate::image_workflow::{edited, image};
use crate::pipeline::workflow;
use crate::private_base_caches::GIT_LOCK;
use crate::private_sources::{SECTION, private_repo};
use crate::release_fixture::{APP, LOCK, release_view};
use crate::yaml_tree::document;

mod fetch_only;

pub(crate) const HANDOFF_SECTION: &str = "[private_sources]\napp_id = 'vars.DEPS_APP_ID'\nprivate_key = 'secrets.DEPS_APP_PRIVATE_KEY'\nenvironment = 'private-sources'\nsigning_public_key = 'abababababababababababababababababababababababababababababababab'\nrepositories = ['acme/shared-lib', 'acme/other-lib']\n";
const ASSET: &str = "[[release_assets]]\nrepo = 'acme/fixtures'\ntag = 'fixtures-2026.11.1'\nasset = 'dataset.tar.zst'\nsha256 = '0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef'\ndest = 'tests/fixtures/dataset'\n";
const TRUSTED_PULL_REQUEST: &str = "github.event.pull_request.head.repo.full_name == github.repository && !endsWith(github.actor, '[bot]') && !endsWith(github.event.pull_request.user.login, '[bot]')";
const BINARY: &str = "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n";
const PRODUCER: &str = "private-sources";

fn ci(roots: &[&str], config: &str) -> Result<Value, Box<dyn Error>> {
    let mut repo = private_repo(roots, config, "0.1.125")?;
    for root in roots {
        let lock = RepoPath::new(*root)?.sibling(&RepoPath::new("Cargo.lock")?);
        repo.files.insert(lock, GIT_LOCK.as_bytes().to_vec());
    }
    Ok(document(&workflow(&repo)?)?)
}

fn release(config: &str) -> Result<Value, Box<dyn Error>> {
    let mut view = release_view(&[APP], Some(BINARY))?;
    view.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{config}").into_bytes(),
    );
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", "0.1.125").into_bytes());
    let mut files = expected_files(&view)?;
    let text = files
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("no release.yml")?;
    Ok(document(&text)?)
}

fn image_with_assets() -> Result<Value, Box<dyn Error>> {
    image(&edited("image-private-handoff", |text| format!("{text}\n{ASSET}"))?)
}

fn steps(job: &Value) -> &[Value] {
    job["steps"].as_array().map_or(&[], Vec::as_slice)
}

fn runs(step: &Value, needle: &str) -> bool {
    step["run"].as_str().is_some_and(|run| run.contains(needle))
}

fn position(job: &Value, needle: &str) -> Result<usize, Box<dyn Error>> {
    steps(job)
        .iter()
        .position(|step| runs(step, needle))
        .ok_or_else(|| format!("no step runs {needle}").into())
}

fn consumers(tree: &Value) -> Vec<(&str, &Value)> {
    tree["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, job)| steps(job).iter().any(|step| runs(step, "sources open")))
        .map(|(id, job)| (id.as_str(), job))
        .collect()
}

#[test]
fn only_the_private_sources_job_references_the_app_private_key() -> TestResult {
    let config = format!("{HANDOFF_SECTION}{ASSET}");
    let trees = [
        ci(&["Cargo.toml", "tools/Cargo.toml"], &config)?,
        release(&config)?,
        image_with_assets()?,
    ];
    for tree in &trees {
        assert!(tree["jobs"][PRODUCER].is_object(), "{tree}");
        for (id, job) in tree["jobs"].as_object().ok_or("no jobs")? {
            for secret in ["DEPS_APP_PRIVATE_KEY", "sources_signing_key"] {
                assert_eq!(
                    job.to_string().contains(secret),
                    id == PRODUCER,
                    "{secret} in {id}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn each_private_sources_fetch_names_only_its_jobs_roots() -> TestResult {
    let config = HANDOFF_SECTION.to_owned();
    let tree = ci(&["Cargo.toml", "tools/Cargo.toml"], &config)?;
    let consumers = consumers(&tree);
    assert!(consumers.len() >= 2, "{tree}");
    let mut named = Vec::new();
    for (id, job) in consumers {
        let anonymous = steps(job)
            .iter()
            .find(|step| runs(step, "fetch --anonymous"))
            .ok_or("no anonymous fetch")?;
        let stage = format!("/velnor-sources/{id}");
        let produced: Vec<&Value> = steps(&tree["jobs"][PRODUCER])
            .iter()
            .filter(|step| {
                step["env"]["CARGO_HOME"]
                    .as_str()
                    .is_some_and(|home| home.ends_with(&stage))
            })
            .collect();
        assert!(!produced.is_empty(), "{id}");
        let wanted = anonymous["run"]
            .as_str()
            .ok_or("no run")?
            .replace("fetch --anonymous", "fetch");
        let own: Vec<&&Value> = produced
            .iter()
            .filter(|fetch| fetch["run"].as_str() == Some(wanted.as_str()))
            .collect();
        assert_eq!(own.len(), 1, "{id}: {wanted}");
        assert_eq!(
            own[0]["env"]["VELNOR_FETCH_MANIFESTS"],
            anonymous["env"]["VELNOR_FETCH_MANIFESTS"],
            "{id}"
        );
        for fill in produced.iter().filter(|fetch| fetch["run"].as_str() != Some(wanted.as_str())) {
            assert!(
                fill["if"].as_str().is_some_and(|text| text.contains("default_branch")),
                "{id}: {fill}"
            );
        }
        named.push(wanted);
    }
    named.sort();
    named.dedup();
    assert!(named.len() >= 2, "{named:?}");
    for tree in [tree, release(&config)?, image_with_assets()?] {
        for (id, job) in tree["jobs"].as_object().ok_or("no jobs")? {
            for step in steps(job) {
                let uploads = step["uses"]
                    .as_str()
                    .is_some_and(|uses| uses.starts_with("actions/upload-artifact"));
                let named = step["with"]["name"].as_str().unwrap_or_default();
                assert!(!(uploads && named.starts_with("velnor-key-")), "{id}: {step}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_fork_or_bot_pull_request_run_waits_for_no_copy() -> TestResult {
    let tree = ci(&["Cargo.toml"], HANDOFF_SECTION)?;
    assert!(
        tree["jobs"][PRODUCER]["if"]
            .as_str()
            .is_some_and(|text| text.contains(TRUSTED_PULL_REQUEST)),
        "{tree}"
    );
    let consumers = consumers(&tree);
    if consumers.is_empty() {
        return Err("no job opens a copy".into());
    }
    for (id, job) in consumers {
        for needle in ["sources keygen", "sources open"] {
            let step = &steps(job)[position(job, needle)?];
            assert!(
                step["if"]
                    .as_str()
                    .is_some_and(|text| text.contains(TRUSTED_PULL_REQUEST)),
                "{id} {needle}"
            );
        }
        let key = steps(job)
            .iter()
            .find(|step| step["name"].as_str().is_some_and(|name| name.starts_with("velnor-key")))
            .ok_or("no velnor-key step")?;
        assert!(
            key["if"]
                .as_str()
                .is_some_and(|text| text.contains(TRUSTED_PULL_REQUEST)),
            "{id}"
        );
    }
    Ok(())
}

#[test]
fn a_compiling_job_opens_its_copy_before_any_checkout_code_and_holds_no_token() -> TestResult {
    for channel in [Some("1.99.1"), None] {
        let mut repo = private_repo(&["Cargo.toml"], HANDOFF_SECTION, "0.1.125")?;
        if let Some(channel) = channel {
            let toolchain = RepoPath::new("rust-toolchain.toml")?;
            repo.tracked_paths.insert(toolchain.clone());
            repo.files.insert(
                toolchain,
                format!("[toolchain]\nchannel = \"{channel}\"\n").into_bytes(),
            );
        }
        let tree = document(&workflow(&repo)?)?;
        for (id, job) in consumers(&tree) {
            let keygen = position(job, "sources keygen")?;
            let open = position(job, "sources open")?;
            let install = position(job, "rustup toolchain install")?;
            let fetch = position(job, "fetch --anonymous")?;
            let mise = steps(job)
                .iter()
                .position(|step| step["uses"].as_str().is_some_and(|uses| uses.starts_with("jdx/mise-action")))
                .ok_or("no mise")?;
            let key = steps(job)
                .iter()
                .position(|step| step["name"].as_str().is_some_and(|name| name.starts_with("velnor-key")))
                .ok_or("no velnor-key step")?;
            assert!(
                keygen < key && key < open && open < install && install < fetch && fetch < mise,
                "{id} {channel:?}"
            );
            assert_eq!(
                steps(job)[install]["run"],
                "rustup toolchain install 1.99.1 --profile minimal --no-self-update",
                "{id} {channel:?}"
            );
            assert!(
                steps(job)[install]["env"].is_null(),
                "{id} {channel:?}"
            );
            assert_eq!(
                steps(job)[fetch]["env"]["RUSTUP_TOOLCHAIN"],
                "1.99.1",
                "{id} {channel:?}"
            );
            assert!(
                steps(job).iter().any(|step| step["id"] == "private-check"),
                "{id} {channel:?}"
            );
            let text = job.to_string();
            for forbidden in ["app-token", "private-token\"", "VELNOR_PRIVATE_TOKEN", "secrets."] {
                assert!(
                    !text.contains(forbidden),
                    "{id} {channel:?}: {forbidden}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn the_hand_off_refuses_a_trusted_runner() -> TestResult {
    let trusted = format!(
        "runner = 'ubuntu-26.04-scale-set'\ntrusted_runner = 'ubuntu-26.04-scale-set-trusted'\n{HANDOFF_SECTION}"
    );
    let repo = private_repo(&["Cargo.toml"], &trusted, "0.1.125")?;
    let error = workflow(&repo).err().ok_or("accepted")?;
    assert_eq!(
        *error
            .downcast::<GenerateError>()
            .map_err(|_| "not a generate error")?,
        GenerateError::PrivateSources(PrivateSourcesRefusal::TrustedRunner)
    );
    Ok(())
}

fn asset_step(step: &Value) -> Result<usize, Box<dyn Error>> {
    let condition = step["if"].as_str().unwrap_or_default();
    let id = step["id"].as_str().unwrap_or_default();
    let name = step["name"].as_str().unwrap_or_default();
    let needs: &[&str] = if id == "release-assets-token" {
        &["allowed == 'true'", "cache-hit != 'true'"]
    } else if id == "release-assets-check" {
        &["merge_group"]
    } else if name.starts_with("Save the verified release asset") {
        &[
            "steps.private_repo.outputs.private == 'true'",
            "steps.release-assets-fetch.outcome == 'success'",
            "github.event.repository.default_branch",
            "github.event_name == 'push'",
        ]
    } else if id.starts_with("release-asset-") {
        &["steps.private_repo.outputs.private == 'true'"]
    } else {
        return Ok(0);
    };
    for wanted in needs {
        if !condition.contains(wanted) {
            return Err(format!("{name}: {wanted} is missing from {condition:?}").into());
        }
    }
    Ok(1)
}

#[test]
fn the_private_sources_job_fetches_only_with_a_token_and_stages_by_selection() -> TestResult {
    let config = format!("{HANDOFF_SECTION}{ASSET}");
    let trees = [
        ci(&["Cargo.toml", "tools/Cargo.toml"], &config)?,
        release(&config)?,
        image_with_assets()?,
    ];
    for (index, tree) in trees.iter().enumerate() {
        let producer = &tree["jobs"][PRODUCER];
        let (mut fetched, mut asset_steps) = (0, 0);
        let mut staged: Vec<String> = Vec::new();
        for step in steps(producer) {
            let run = step["run"].as_str().unwrap_or_default();
            let condition = step["if"].as_str().unwrap_or_default();
            asset_steps += asset_step(step)?;
            if run.contains("sources stage ") {
                let arguments: Vec<&str> = run.split_whitespace().collect();
                let job_key = arguments
                    .windows(2)
                    .find(|arguments| arguments[0] == "--job-key")
                    .map(|arguments| arguments[1])
                    .ok_or("sources stage has no --job-key")?;
                let expects_empty = !steps(&tree["jobs"][job_key]).iter().any(|step| {
                    step["id"].as_str().is_some_and(|id| id.starts_with("sources_"))
                        && step["uses"]
                            .as_str()
                            .is_some_and(|uses| uses.starts_with("actions/cache/restore@"))
                });
                assert_eq!(
                    arguments.iter().filter(|arg| **arg == "--empty").count(),
                    usize::from(expects_empty),
                    "{run}"
                );
                staged.push(job_key.to_owned());
                assert!(!condition.contains(".outputs.token"), "{condition}");
            } else if run.contains("fetch-assets") {
                assert!(
                    condition.contains(".outputs.token != ''") && condition.contains("cache-hit"),
                    "{condition}"
                );
            } else if run.contains("fetch ") {
                fetched += 1;
                assert!(condition.contains(".outputs.token != ''"), "{run}: {condition}");
            }
            if run.contains("sources seal ") {
                assert_eq!(condition, "${{ !cancelled() }}");
            }
        }
        staged.sort();
        let mut expected: Vec<String> = consumers(tree)
            .into_iter()
            .filter(|(_, job)| steps(job).iter().any(|step| runs(step, "fetch --anonymous")))
            .map(|(id, _)| id.to_owned())
            .collect();
        expected.sort();
        assert_eq!(staged, expected, "{producer}");
        assert!(fetched >= 1, "{producer}");
        assert_eq!(asset_steps > 0, index == 0, "{producer}");
        assert!(producer["name"].is_null(), "{producer}");
    }
    assert_eq!(trees[0]["jobs"][PRODUCER]["cache-mode"], "write");
    Ok(())
}

#[test]
fn a_table_without_the_keys_is_refused_from_the_hand_off_helper_and_a_mirror_is_refused() -> TestResult {
    let refused = |config: String| -> Result<GenerateError, Box<dyn Error>> {
        let repo = private_repo(&["Cargo.toml"], &config, "0.1.125")?;
        let error = workflow(&repo).err().ok_or("accepted")?;
        Ok(*error
            .downcast::<GenerateError>()
            .map_err(|_| "not a generate error")?)
    };
    assert!(matches!(
        refused(SECTION.to_owned())?,
        GenerateError::PrivateSources(PrivateSourcesRefusal::HandoffKeys(_))
    ));
    let self_hosted = format!("runner = 'ubuntu-26.04'\nhosted = false\n{HANDOFF_SECTION}");
    assert_eq!(
        refused(self_hosted)?,
        GenerateError::PrivateSources(PrivateSourcesRefusal::ProducerNotHosted(
            "ubuntu-26.04".to_owned()
        ))
    );
    let mirror = "[crates_mirror]\nrunner = 'mirror-box'\nregistry = 'sparse+https://crates-mirror.velnor-system.svc.cluster.local/index/'\ncainfo = '/opt/velnor/crates-mirror/ca-bundle.pem'\n";
    let both = format!("runner = 'mirror-box'\n{HANDOFF_SECTION}{mirror}");
    assert_eq!(refused(both)?, GenerateError::PrivateSources(PrivateSourcesRefusal::CratesMirror));
    Ok(())
}

#[test]
fn the_recipient_list_calls_no_status_function() -> TestResult {
    let config = format!("{HANDOFF_SECTION}{ASSET}");
    let trees = [
        ci(&["Cargo.toml", "tools/Cargo.toml"], &config)?,
        release(&config)?,
        image_with_assets()?,
    ];
    for tree in &trees {
        for step in steps(&tree["jobs"][PRODUCER]) {
            let env = step["env"].to_string();
            for status in ["cancelled()", "success()", "failure()", "always()"] {
                assert!(!env.contains(status), "{status}: {step}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_lint_named_like_a_compiling_job_is_refused() -> TestResult {
    let config = format!("{HANDOFF_SECTION}[[lint]]\nkind = 'mise-task'\ntask = 'check'\nname = 'rust'\n");
    let mut repo = private_repo(&["Cargo.toml"], &config, "0.1.125")?;
    let mise = velnor_model::RepoPath::new("mise.toml")?;
    let mut text = repo.files.get(&mise).cloned().ok_or("no mise.toml")?;
    text.extend_from_slice(b"\n[tasks.check]\nrun = 'true'\n");
    repo.files.insert(mise, text);
    let error = workflow(&repo).err().ok_or("accepted")?;
    assert_eq!(
        *error
            .downcast::<GenerateError>()
            .map_err(|_| "not a generate error")?,
        GenerateError::PrivateSources(PrivateSourcesRefusal::DuplicateJobName("rust".to_owned()))
    );
    Ok(())
}
