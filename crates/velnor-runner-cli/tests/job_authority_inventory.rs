// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

#[path = "job_authority_inventory/round_trip.rs"]
mod round_trip;

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const ACCEPTED: &str = "empty secret";
const REFUSAL: &str = "Config is invalid.";
const BRANCH_RESTRICTED: [&str; 12] = [
    "--source-policy-mode",
    "branch-restricted",
    "--event",
    "pull_request",
    "--event",
    "push",
    "--event",
    "merge_group",
    "--branch",
    "main",
    "--pull-request-rule",
    "*:42:main:42:feature",
];

const ARTIFACT_SHA256: &str = "8a7852af13610acee22317e764266301a83884595823a9b006a525d395cfa543";

fn inventory_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../generator/samples/velnor-new/expected/.velnor/job-authority-inventory.json")
}

fn identity() -> TestResult<(String, String)> {
    let inventory: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(inventory_path())?)?;
    let source = inventory["generator_source_sha"]
        .as_str()
        .ok_or("no generator source sha")?;
    Ok((source.to_owned(), ARTIFACT_SHA256.to_owned()))
}

fn connect(
    state: &Path,
    inventory: &Path,
    source_sha: &str,
    artifact: &str,
    policy: &[&str],
) -> TestResult<Output> {
    Ok(Command::new(env!("CARGO_BIN_EXE_velnor-host"))
        .arg("--state")
        .arg(state)
        .args(["connect", "--connection-id", "conn-inventory-1"])
        .args(["--repo", "owner/repo", "--repository-id", "42"])
        .arg("--job-authority-inventory")
        .arg(inventory)
        .args(["--job-authority-generator-source-sha", source_sha])
        .args(["--job-authority-generator-artifact-sha256", artifact])
        .args(["--job-authority-generation", "1"])
        .args(["--scale-set", "ubuntu-26.04-scale-set"])
        .args(["--scale-set-label", "velnor"])
        .args(["--scale-set-label", "ubuntu-26.04-scale-set"])
        .args(policy)
        .args(["--platform", "linux/amd64", "--max-jobs", "1"])
        .args(["--docker-context", "orbstack"])
        .args(["--endpoint", "unix:///var/run/docker.sock"])
        .args(["--runner-cpu-millicores", "1000"])
        .args(["--runner-memory-bytes", "1073741824"])
        .args(["--dind-cpu-millicores", "1000"])
        .args(["--dind-memory-bytes", "1073741824"])
        .args(["--operational-memory-reserve-bytes", "1073741824"])
        .stdin(Stdio::null())
        .output()?)
}

#[test]
fn connect_reports_unsupported_job_authority_inventory_schema() -> TestResult {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().canonicalize()?;
    let (source_sha, artifact) = identity()?;
    let inventory = state.join("unsupported-schema.json");
    std::fs::write(
        &inventory,
        format!(
            "{{\"schema_version\":2,\"generator_source_sha\":\"{source_sha}\",\"inventory_sha256\":\"57308e8d75b6f5d4ea1554a9a07ad6c8aba03c66ffd4ee9f1a0871483b8358de\",\"workflows\":[]}}"
        ),
    )?;
    let output = connect(
        &state,
        &inventory,
        &source_sha,
        &artifact,
        &BRANCH_RESTRICTED,
    )?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(
        stderr.contains("the job-authority inventory is schema 2, expected 1; regenerate the job-authority inventory"),
        "{stderr}"
    );
    assert!(!stderr.contains(REFUSAL), "{stderr}");
    Ok(())
}

#[test]
fn connect_accepts_generated_inventory() -> TestResult {
    let scratch = tempfile::tempdir()?;
    let state = scratch.path().canonicalize()?;
    let generated = std::fs::read_to_string(inventory_path())?;
    let (source_sha, artifact) = identity()?;

    let accepted = state.join("accepted.json");
    std::fs::write(&accepted, &generated)?;
    let output = connect(
        &state,
        &accepted,
        &source_sha,
        &artifact,
        &BRANCH_RESTRICTED,
    )?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(ACCEPTED), "{stderr}");
    assert!(!stderr.contains(REFUSAL), "{stderr}");

    let (job_key, _) = generated
        .split_once("\"job_key\": \"")
        .and_then(|(_, rest)| rest.split_once('"'))
        .ok_or("the inventory lists no job")?;
    let tampered = state.join("tampered.json");
    std::fs::write(
        &tampered,
        generated.replacen(job_key, &format!("{job_key}-edited"), 1),
    )?;
    let output = connect(
        &state,
        &tampered,
        &source_sha,
        &artifact,
        &BRANCH_RESTRICTED,
    )?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains(REFUSAL), "{stderr}");
    Ok(())
}
