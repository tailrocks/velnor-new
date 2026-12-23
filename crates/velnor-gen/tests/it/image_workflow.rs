// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_gen::expected_files;
use velnor_model::{RepoPath, RepoView};

use crate::facts::TestResult;
use crate::golden::{load, samples};
use crate::yaml_tree::document;

pub(crate) const SAMPLES: [&str; 3] = ["image-plain", "image-ghcr", "image-workspace"];
const WORKFLOW: &str = ".github/workflows/image.yml";
pub(crate) const CONFIG: &str = ".velnor/rust-ci.toml";

pub(crate) fn sample(name: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    load(&samples().join(name))
}

pub(crate) fn edited(
    name: &str,
    change: impl FnOnce(String) -> String,
) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = sample(name)?;
    let path = RepoPath::new(CONFIG)?;
    let text = String::from_utf8(view.files.remove(&path).ok_or("no config")?)?;
    view.files.insert(path, change(text).into_bytes());
    Ok(view)
}

pub(crate) fn image(view: &RepoView) -> Result<Value, Box<dyn std::error::Error>> {
    let mut files = expected_files(view)?;
    let text = files
        .remove(&RepoPath::new(WORKFLOW)?)
        .ok_or("no image workflow")?;
    Ok(document(&text)?)
}

pub(crate) fn rendered(name: &str) -> Result<Value, Box<dyn std::error::Error>> {
    image(&sample(name)?)
}

pub(crate) fn pinned_plain() -> Result<RepoView, Box<dyn std::error::Error>> {
    let pin = format!(
        "[image.pinned]\nsource_sha = \"{}\"\ncheckout_sha = \"{}\"\ntree_sha = \"{}\"\npull_request = 192\nimage_run = 123\nci_run = 124\nartifact_id = 125\nartifact_sha256 = \"{}\"\nbinary_sha256 = \"{}\"\n\n[[image.registry]]",
        "1".repeat(40),
        "2".repeat(40),
        "3".repeat(40),
        "a".repeat(64),
        "b".repeat(64)
    );
    edited("image-plain", |text| {
        text.replace("attestations = false", "attestations = true")
            .replace("[[image.registry]]", &pin)
    })
}

pub(crate) fn pinned_plain_with_older_helper() -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = pinned_plain()?;
    let lock = RepoPath::new(".velnor/rust-ci.lock")?;
    let original = String::from_utf8(view.files.remove(&lock).ok_or("no lock")?)?;
    view.files.insert(
        lock,
        original.replacen("0.1.132", "0.1.121", 1).into_bytes(),
    );
    Ok(view)
}

pub(crate) fn jobs(
    workflow: &Value,
) -> Result<&serde_json::Map<String, Value>, Box<dyn std::error::Error>> {
    Ok(workflow["jobs"].as_object().ok_or("no jobs")?)
}

pub(crate) fn steps(job: &Value) -> Vec<&Value> {
    job["steps"]
        .as_array()
        .map_or_else(Vec::new, |steps| steps.iter().collect())
}

pub(crate) fn step_named<'a>(
    job: &'a Value,
    name: &str,
) -> Result<&'a Value, Box<dyn std::error::Error>> {
    steps(job)
        .into_iter()
        .find(|step| {
            step["name"]
                .as_str()
                .is_some_and(|text| text.contains(name))
        })
        .ok_or_else(|| format!("no step named {name}").into())
}

pub(crate) fn uses_of<'a>(job: &'a Value, action: &str) -> Vec<&'a Value> {
    steps(job)
        .into_iter()
        .filter(|step| {
            step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with(action))
        })
        .collect()
}

#[test]
fn no_trigger_can_start_an_image_run_by_hand_or_from_another_workflow() -> TestResult {
    for name in SAMPLES {
        let workflow = rendered(name)?;
        let triggers: Vec<&str> = workflow["on"]
            .as_object()
            .ok_or("no triggers")?
            .keys()
            .map(String::as_str)
            .collect();
        assert!(
            triggers
                .iter()
                .all(|trigger| matches!(*trigger, "pull_request" | "merge_group" | "push")),
            "{name}: {triggers:?}"
        );
        assert_eq!(workflow["permissions"], serde_json::json!({}), "{name}");
        let types = workflow["on"]["pull_request"]["types"].to_string();
        assert!(
            types.contains("edited"),
            "{name}: a retargeted pull request is checked again"
        );
        crate::image_check_label::the_build_gate_follows_the_label_and_the_edit(name, &workflow)?;
    }
    Ok(())
}

#[test]
fn registry_credentials_reach_only_the_publish_and_promote_jobs() -> TestResult {
    for name in SAMPLES {
        let workflow = rendered(name)?;
        for (id, job) in jobs(&workflow)? {
            let text = job.to_string();
            let privileged =
                id.ends_with("-publish") || id.ends_with("-advance") || id.ends_with("-promote");
            let uses_login = if name == "image-ghcr" {
                privileged
            } else {
                id.ends_with("-advance") || id.ends_with("-promote")
            };
            assert_eq!(text.contains("DOCKERHUB"), privileged, "{name} {id}");
            assert_eq!(
                job["environment"] == "images",
                privileged,
                "{name} {id} environment"
            );
            assert_eq!(
                text.contains("docker/login-action"),
                uses_login,
                "{name} {id} login"
            );
        }
    }
    Ok(())
}

#[test]
fn the_compile_job_is_unprivileged_and_reached_only_by_trusted_events() -> TestResult {
    for name in SAMPLES {
        let workflow = rendered(name)?;
        let job = &workflow["jobs"][format!("image-{}-build", name_of(name))];
        let private = name == "image-ghcr";
        let scopes = if private {
            serde_json::json!({"contents": "read", "pull-requests": "read"})
        } else {
            serde_json::json!({"contents": "read"})
        };
        assert_eq!(job["permissions"], scopes, "{name}");
        assert!(job.get("environment").is_none(), "{name}");
        let condition = job["if"].as_str().ok_or("no condition")?;
        assert!(
            condition.contains("github.ref == 'refs/heads/main'"),
            "{name}"
        );
        assert!(
            condition
                .contains("github.event.pull_request.head.repo.full_name == github.repository"),
            "{name}"
        );
        assert!(
            condition.contains("github.event_name == 'merge_group'"),
            "{name}"
        );
    }
    Ok(())
}

pub(crate) fn name_of(sample: &str) -> &'static str {
    match sample {
        "image-plain" => "plain-svc",
        "image-ghcr" => "cluster-svc",
        _ => "multi-bin-svc",
    }
}

#[test]
fn only_a_push_to_the_default_branch_of_this_repository_reaches_the_gate_and_the_publish_job()
-> TestResult {
    for name in SAMPLES {
        let workflow = rendered(name)?;
        for id in [
            "image-gate".to_owned(),
            format!("image-{}-publish", name_of(name)),
        ] {
            let part = id.as_str();
            let condition = workflow["jobs"][part]["if"]
                .as_str()
                .ok_or("no condition")?
                .to_owned();
            assert!(
                condition.contains("github.event_name == 'push'"),
                "{name} {part}"
            );
            assert!(
                condition.contains("github.ref == 'refs/heads/main'"),
                "{name} {part}"
            );
            assert!(
                condition.contains(&format!("github.repository == '{name}'")),
                "{name} {part}"
            );
            assert!(!condition.contains("pull_request"), "{name} {part}");
        }
    }
    Ok(())
}

#[test]
fn the_pushed_image_carries_the_commit_tags_the_source_labels_and_the_declared_attestations()
-> TestResult {
    for (name, attested) in [
        ("image-plain", false),
        ("image-ghcr", true),
        ("image-workspace", true),
    ] {
        let workflow = rendered(name)?;
        let legacy = name == "image-ghcr";
        let job_name = format!("image-{}-{}", name_of(name), if legacy { "publish" } else { "oci" });
        let step_name = if legacy { "Build and push" } else { "OCI archive" };
        let with = &step_named(&workflow["jobs"][&job_name], step_name)?["with"];
        assert_eq!(with["platforms"], "linux/amd64");
        if legacy {
            assert_eq!(with["push"], true);
            for line in with["tags"].as_str().ok_or("no tags")?.lines() {
                assert!(line.ends_with(":sha-${{ github.sha }}"), "{line}");
            }
        } else {
            assert_eq!(with["push"], false);
            assert_eq!(with["outputs"], "type=oci,dest=${{ runner.temp }}/oci.tar");
            let publish = &workflow["jobs"][format!("image-{}-publish", name_of(name))];
            let run = step_named(publish, "Push the")?["run"].as_str().ok_or("no run")?;
            assert!(run.contains("--tag \"sha-$COMMIT\"") && run.contains("--attestations") == attested);
        }
        let labels = with["labels"].as_str().ok_or("no labels")?;
        assert!(labels.contains(
            "org.opencontainers.image.source=${{ github.server_url }}/${{ github.repository }}"
        ));
        assert!(labels.contains("org.opencontainers.image.revision=${{ github.sha }}"));
        if attested {
            assert_eq!(with["provenance"], "mode=max");
            assert_eq!(with["sbom"], true);
        } else {
            assert_eq!(with["provenance"], false);
            assert_eq!(with["sbom"], false);
        }
        assert!(with.get("cache-from").is_none() && with.get("cache-to").is_none());
    }
    Ok(())
}

#[test]
fn no_builder_records_the_github_event_in_the_provenance_of_an_image() -> TestResult {
    let mut workflows = vec![
        ("image-plain-svc-pinned-oci", image(&pinned_plain()?)?),
        ("image-plain-svc-pinned-publish", image(&pinned_plain_with_older_helper()?)?),
    ];
    for (name, job) in [
        ("image-plain", "image-plain-svc-oci"),
        ("image-ghcr", "image-cluster-svc-publish"),
        ("image-workspace", "image-multi-bin-svc-oci"),
    ] {
        workflows.push((job, rendered(name)?));
    }
    for (building_job, workflow) in workflows {
        let builders = |job: &Value| uses_of(job, "docker/setup-buildx-action").len();
        assert_eq!(builders(&workflow["jobs"][building_job]), 1, "{building_job}");
        for (id, job) in jobs(&workflow)? {
            for builder in uses_of(job, "docker/setup-buildx-action") {
                let options = builder["with"]["driver-opts"].as_str().ok_or("no driver options")?;
                assert!(
                    options.split(',').any(|option| option == "provenance-add-gha=false"),
                    "{id}: {options}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn a_second_registry_adds_one_login_and_one_sha_tag_while_a_single_one_has_one_login() -> TestResult
{
    let plain = rendered("image-plain")?;
    let both = rendered("image-ghcr")?;
    let logins =
        |workflow: &Value, id: &str| uses_of(&workflow["jobs"][id], "docker/login-action").len();
    assert_eq!(logins(&plain, "image-plain-svc-publish"), 0);
    assert_eq!(logins(&plain, "image-plain-svc-promote"), 1);
    assert_eq!(logins(&both, "image-cluster-svc-publish"), 2);
    let publish = &both["jobs"]["image-cluster-svc-publish"];
    let tags = step_named(publish, "Build and push")?["with"]["tags"]
        .as_str()
        .ok_or("no tags")?
        .to_owned();
    assert_eq!(tags.lines().count(), 2);
    assert!(tags.contains("ghcr.io/acme/cluster-svc:sha-${{ github.sha }}"));
    let permissions = &publish["permissions"];
    assert_eq!(permissions["packages"], "write");
    assert!(
        plain["jobs"]["image-plain-svc-publish"]["permissions"]
            .get("packages")
            .is_none()
    );
    Ok(())
}

#[test]
fn a_release_tag_promotes_the_pushed_digest_and_never_builds() -> TestResult {
    for name in SAMPLES {
        let workflow = rendered(name)?;
        let promote = &workflow["jobs"][format!("image-{}-promote", name_of(name))];
        assert!(
            uses_of(promote, "docker/build-push-action").is_empty(),
            "{name}"
        );
        let promoting: Vec<&str> = steps(promote)
            .into_iter()
            .filter_map(|step| step["run"].as_str())
            .filter(|run| run.contains("image promote"))
            .collect();
        let registries = if name == "image-ghcr" { 2 } else { 1 };
        assert_eq!(promoting.len(), 1, "{name}");
        assert_eq!(
            promoting[0].matches("--image=").count(),
            registries,
            "{name}"
        );
        assert!(
            !promote.to_string().contains("imagetools create"),
            "{name}: the tag is added by the helper after it compared digests"
        );
        let authority = &workflow["jobs"][format!("image-{}-authority", name_of(name))];
        let condition = authority["if"].as_str().ok_or("no condition")?;
        assert!(
            condition.contains("startsWith(github.ref, 'refs/tags/"),
            "{name}"
        );
        assert_eq!(
            promote["needs"],
            serde_json::json!([format!("image-{}-authority", name_of(name))])
        );
    }
    Ok(())
}

#[test]
fn a_private_docker_hub_repository_is_checked_before_login_and_a_ghcr_only_publish_has_no_check()
-> TestResult {
    let workflow = rendered("image-ghcr")?;
    let publish = &workflow["jobs"]["image-cluster-svc-publish"];
    let step_pos = |job: &serde_json::Value, prefix: &str| {
        steps(job).iter().position(|step| {
            step["name"]
                .as_str()
                .is_some_and(|name| name.starts_with(prefix))
        })
    };
    let check = step_pos(publish, "Refuse to push").ok_or("no preflight")?;
    let login = step_pos(publish, "Log in").ok_or("no login")?;
    assert!(check < login);
    let edited = edited("image-plain", |text| {
        text.replace(
            "token = \"secrets.DOCKERHUB_TOKEN\"\n",
            "token = \"secrets.DOCKERHUB_TOKEN\"\nvisibility = \"public\"\n",
        )
    })?;
    let public = image(&edited)?;
    assert!(step_pos(&public["jobs"]["image-plain-svc-publish"], "Refuse to push").is_none());
    Ok(())
}

#[test]
fn the_compile_step_names_the_glibc_target_the_selection_and_the_staged_directory() -> TestResult {
    let ghcr = rendered("image-ghcr")?;
    let build = &ghcr["jobs"]["image-cluster-svc-build"];
    assert_eq!(
        step_named(build, "Compile")?["run"],
        ". \"$VELNOR_EXEC\" run -- cargo zigbuild --release --locked --offline --target-dir target --target x86_64-unknown-linux-gnu.2.41 --package cluster-svc --bin cluster-svc"
    );
    assert_eq!(
        step_named(build, "Stage the cluster-svc binaries")?["run"],
        ". \"$VELNOR_EXEC\" image stage --target-dir target --profile release --glibc 2.41 --openssl none --private-under \"$RUNNER_TEMP\" --bin cluster-svc"
    );
    let workspace = rendered("image-workspace")?;
    let build = &workspace["jobs"]["image-multi-bin-svc-build"];
    let compile = step_named(build, "Compile")?;
    assert_eq!(compile["working-directory"], "backend-rust");
    assert_eq!(
        compile["run"],
        ". \"$VELNOR_EXEC\" run -- cargo zigbuild --release --locked --target-dir target --target x86_64-unknown-linux-gnu.2.36 --package legacy-server --package legacy-migrate --bin legacy-server --bin legacy-migration --features tls"
    );
    assert_eq!(
        step_named(build, "Stage the multi-bin-svc binaries")?["run"],
        ". \"$VELNOR_EXEC\" image stage --target-dir backend-rust/target --profile release --glibc 2.36 --openssl sysroot --private-under \"$RUNNER_TEMP\" --bin legacy-server --bin legacy-migration"
    );
    assert!(
        step_named(build, "OpenSSL sysroot")?["run"]
            .as_str()
            .is_some_and(|run| run.contains("--lock .velnor/image-sysroot.lock"))
    );
    Ok(())
}

#[test]
fn the_publish_job_checks_out_only_the_dockerfile_and_its_inputs_and_downloads_the_binaries()
-> TestResult {
    let ghcr = rendered("image-ghcr")?;
    let publish = &ghcr["jobs"]["image-cluster-svc-publish"];
    let checkout = &uses_of(publish, "actions/checkout")[0]["with"];
    assert_eq!(
        checkout["sparse-checkout"],
        "/Dockerfile\n/Dockerfile.dockerignore\n/.dockerignore\n/migrations\n"
    );
    assert_eq!(checkout["sparse-checkout-cone-mode"], false);
    assert_eq!(checkout["persist-credentials"], false);
    let download = &uses_of(publish, "actions/download-artifact")[0]["with"];
    assert_eq!(download["name"], "image-cluster-svc");
    assert_eq!(download["path"], "dist");
    Ok(())
}
