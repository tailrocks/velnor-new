// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoView;
use velnor_rust::LOCK_PATH;

use crate::facts::TestResult;
use crate::lint_gate::{needs_of, spec, verdict};
use crate::lint_lane::{LINT, repo, runs};
use crate::lock::{COMMIT_FILE, SUMS};
use crate::lock_archive::{ARCHIVE_SUMS, BINARY_SUMS, archive_lock_at};
use crate::pipeline::{view, workflow};

pub(crate) const CHECK: &str = "[[lint]]\nkind = 'generated-check'\n";
pub(crate) const CHECK_HELPER: &str = "0.1.110";
const ID: &str = "lint-generated-check";
const X64: &str = "2a3ff18c1c5fc61a10aa66976ccf1fe669daa4af4eafec260b4c87d81afdf8f9";
const ARM64: &str = "300f6b8a0d89cfe0643433710d7df3453c3524e7ff84c7dfc84854a78c7e120c";

fn locked(config: &str, lock: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = repo(config)?;
    view.tracked_paths.insert(LOCK_PATH);
    view.files.insert(LOCK_PATH, lock.as_bytes().to_vec());
    Ok(view)
}

pub(crate) fn rendered(config: &str) -> Result<String, Box<dyn std::error::Error>> {
    workflow(&locked(config, &archive_lock_at(CHECK_HELPER)?)?)
}

pub(crate) fn job(text: &str) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(crate::yaml_tree::document(text)?["jobs"][ID].clone())
}

#[test]
fn the_check_job_runs_on_every_event_with_nothing_but_read_access_to_the_pull_request() -> TestResult
{
    let text = rendered(&format!("{LINT}\n{CHECK}"))?;
    let job = job(&text)?;
    assert!(job.is_object(), "{text}");
    assert_eq!(job["permissions"], serde_json::json!({"contents": "read"}));
    assert!(job["needs"].is_null() && job["environment"].is_null());
    assert!(!job.to_string().contains("secrets"), "{job}");
    let condition = job["if"].as_str().ok_or("no job condition")?;
    for selector in [
        "draft",
        "labels",
        "label.name",
        "merge_group",
        "skip",
        "outputs",
    ] {
        assert!(!condition.contains(selector), "{selector}: {condition}");
    }
    assert!(
        job["steps"]
            .as_array()
            .ok_or("no steps")?
            .iter()
            .all(|step| step["if"].is_null()),
        "{job}"
    );
    let steps = job["steps"].as_array().ok_or("no steps")?;
    assert_eq!(steps[0]["with"]["persist-credentials"], false);
    assert!(
        steps[0]["uses"]
            .as_str()
            .is_some_and(|uses| uses.starts_with("actions/checkout@"))
    );
    assert_eq!(
        runs(&job).last().map(String::as_str),
        Some("velnor-gen check --verify-release")
    );
    Ok(())
}

#[test]
fn the_check_step_verifies_the_release_without_any_token_or_secret() -> TestResult {
    let text = rendered(CHECK)?;
    let job = job(&text)?;
    let steps = job["steps"].as_array().ok_or("no steps")?;
    let check = steps
        .iter()
        .find(|step| step["run"].as_str() == Some("velnor-gen check --verify-release"))
        .ok_or("no check step runs velnor-gen check --verify-release")?;
    assert_eq!(check["env"], serde_json::Value::Null, "{check}");
    assert!(!check.to_string().contains("GITHUB_TOKEN"), "{check}");
    assert!(!check.to_string().contains("secrets"), "{check}");
    Ok(())
}

#[test]
fn the_check_runs_the_pinned_release_after_its_digest_is_verified_and_never_a_build_of_the_pull_request()
-> TestResult {
    let text = rendered(CHECK)?;
    let job = job(&text)?;
    let install = job["steps"]
        .as_array()
        .ok_or("no steps")?
        .iter()
        .find(|step| {
            step["name"]
                .as_str()
                .is_some_and(|name| name.starts_with("Install velnor-gen"))
        })
        .ok_or("no install step")?;
    let env = &install["env"];
    assert_eq!(
        env["VELNOR_GEN_RELEASE"],
        "https://github.com/tailrocks/velnor-new/releases/download/tools-v0.1.110"
    );
    let archive = env["VELNOR_GEN_ARCHIVE"].as_str().ok_or("no archive")?;
    let digest = env["VELNOR_GEN_SHA256"].as_str().ok_or("no digest")?;
    for (arch, triple, sum) in [("X64", "x86_64", X64), ("ARM64", "aarch64", ARM64)] {
        assert!(
            archive.contains(&format!(
                "runner.arch == '{arch}' && 'velnor-gen-{triple}-unknown-linux-musl.tar.gz'"
            )),
            "{archive}"
        );
        assert!(
            digest.contains(&format!("runner.arch == '{arch}' && '{sum}'")),
            "{digest}"
        );
    }
    let script = env["VELNOR_GEN_INSTALL"].as_str().ok_or("no script")?;
    assert!(
        script.contains(r#"[ "$actual" = "$VELNOR_GEN_SHA256" ] || fail"#),
        "{script}"
    );
    assert!(
        script
            .find("--output")
            .zip(script.find("tar --extract"))
            .is_some_and(|(get, extract)| get < extract)
    );
    assert!(
        script
            .find("SHA256")
            .zip(script.find("tar --extract"))
            .is_some_and(|(check, extract)| check < extract)
    );
    let names = job["steps"]
        .as_array()
        .ok_or("no steps")?
        .iter()
        .filter_map(|step| step["name"].as_str())
        .collect::<Vec<_>>();
    assert!(
        !names
            .iter()
            .any(|name| name.contains("cargo") || name.contains("Build")),
        "{names:?}"
    );
    assert!(!text.contains("cargo build") && !text.contains("cargo install"));
    Ok(())
}

#[test]
fn required_fails_when_the_check_fails_is_cancelled_is_skipped_or_is_missing() -> TestResult {
    let text = rendered(&format!("{LINT}\n{CHECK}"))?;
    assert!(needs_of(&text)?.contains(&ID.to_owned()));
    let gate = spec(&text)?;
    let listed = gate
        .jobs
        .iter()
        .find(|job| job.id.to_string() == ID)
        .ok_or("not in the gate spec")?;
    assert!(listed.when.is_empty(), "the check is expected on every run");
    let (green, table) = verdict(&text, |_| Some("success"))?;
    assert!(green, "{table}");
    for result in ["failure", "cancelled", "skipped"] {
        let (green, table) = verdict(&text, |id| Some(if id == ID { result } else { "success" }))?;
        assert!(!green && table.contains(ID), "{result}: {table}");
    }
    let (green, table) = verdict(&text, |id| (id != ID).then_some("success"))?;
    assert!(!green, "{table}");
    Ok(())
}

#[test]
fn the_check_is_off_unless_a_lint_entry_asks_for_it() -> TestResult {
    assert!(job(&rendered(LINT)?)?.is_null());
    Ok(())
}

#[test]
fn a_lock_without_archive_digests_cannot_install_velnor_gen_so_generation_stops() -> TestResult {
    let raw = velnor_rust::pin_lock(CHECK_HELPER, COMMIT_FILE, SUMS, None)?;
    let result = expected_files(&locked(CHECK, &raw)?);
    assert!(
        matches!(result, Err(GenerateError::GeneratorNotLocked(_))),
        "{result:?}"
    );
    Ok(())
}

#[test]
fn the_check_job_installs_mbx_because_cargo_metadata_runs_through_it() -> TestResult {
    let text = rendered(&format!("{LINT}\n{CHECK}"))?;
    let job = job(&text)?;
    assert!(job.to_string().contains("mr-boxington"), "{job}");
    Ok(())
}

fn on_macos(config: &str, lock: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let config = format!("runner = 'macos-15'\nhosted = false\n\n{config}");
    let mut view = view(&["Cargo.toml"], Some(config.as_bytes()))?;
    view.tracked_paths.insert(LOCK_PATH);
    view.files.insert(LOCK_PATH, lock.as_bytes().to_vec());
    Ok(view)
}

#[test]
fn a_macos_runner_needs_a_macos_velnor_gen_digest_before_the_check_can_install_it() -> TestResult {
    expected_files(&on_macos(CHECK, &archive_lock_at(CHECK_HELPER)?)?)?;
    let linux_only_generator: String = ARCHIVE_SUMS
        .lines()
        .filter(|line| !line.contains("velnor-gen-aarch64-apple-darwin"))
        .flat_map(|line| [line, "\n"])
        .collect();
    let lock = velnor_rust::pin_lock(
        CHECK_HELPER,
        COMMIT_FILE,
        &linux_only_generator,
        Some(BINARY_SUMS),
    )?;
    let result = expected_files(&on_macos(CHECK, &lock)?);
    assert!(
        matches!(result, Err(GenerateError::GeneratorLockLacksMacos { .. })),
        "{result:?}"
    );
    let message = result.err().ok_or("accepted")?.to_string();
    assert!(
        message.contains("macos-arm64") && message.contains("pin-helper"),
        "{message}"
    );
    expected_files(&on_macos("", &lock)?)?;
    Ok(())
}

#[test]
fn a_macos_x64_runner_is_refused_because_no_x64_velnor_gen_archive_is_pinned() -> TestResult {
    for runner in [
        "self-macos-intel",
        "self-macos-13",
        "self-macos-13-large",
        "self-macos-x64",
        "self-macos-amd64",
    ] {
        let config = format!("runner = '{runner}'\nhosted = false\n\n{CHECK}");
        let mut view = view(&["Cargo.toml"], Some(config.as_bytes()))?;
        view.tracked_paths.insert(LOCK_PATH);
        view.files
            .insert(LOCK_PATH, archive_lock_at(CHECK_HELPER)?.into_bytes());
        let result = expected_files(&view);
        assert!(
            matches!(result, Err(GenerateError::GeneratorMacosX64 { .. })),
            "{runner}: {result:?}"
        );
    }
    for runner in ["macos-13", "macos-13-large"] {
        let config = format!("runner = '{runner}'\nhosted = false\n\n{CHECK}");
        let mut view = view(&["Cargo.toml"], Some(config.as_bytes()))?;
        view.tracked_paths.insert(LOCK_PATH);
        view.files
            .insert(LOCK_PATH, archive_lock_at(CHECK_HELPER)?.into_bytes());
        let result = expected_files(&view);
        assert!(
            matches!(result, Err(GenerateError::Detect(_))),
            "{runner}: {result:?}"
        );
    }
    Ok(())
}

#[test]
fn the_generated_check_job_saves_the_tools_it_restored() -> TestResult {
    let text = crate::tools_cache::saver::rendered(crate::events::DENY_MISE)?;
    let steps = crate::tools_cache::saver::steps_of(&text, ID)?;
    let at = |matches: &dyn Fn(&Value) -> bool| steps.iter().position(matches);
    let restore = at(&|step| step["id"] == "toolslocal" || step["id"] == "tools")
        .ok_or("no tools restore")?;
    let record =
        at(&crate::tools_cache::saver::named("Record anchor")).ok_or("no Record anchor")?;
    let save = at(&|step| crate::tools_cache::saver::runs(step, "tools-local save"))
        .ok_or("no tools-local save")?;
    let check = at(&|step| crate::tools_cache::saver::runs(step, "velnor-gen"))
        .ok_or("no generator check")?;
    assert!(
        restore < record && record < save && save < check,
        "{steps:?}"
    );
    let restored = steps[restore + 1..record]
        .iter()
        .find(|step| step["name"] == "Verify tools")
        .ok_or("no Verify tools")?;
    assert_eq!(
        steps[record]["env"]["VELNOR_TOOLS_ANCHOR"], restored["env"]["VELNOR_TOOLS_ANCHOR"],
        "{steps:?}"
    );
    Ok(())
}
