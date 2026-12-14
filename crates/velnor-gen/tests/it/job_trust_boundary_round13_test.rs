// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0


use std::fs;
use std::path::{Path, PathBuf};
use std::process::Output;

use crate::facts::TestResult;
use crate::golden_modes::copy;
use crate::job_trust_boundary_scan::{SECRET_SCAN, Scratch, TOKEN_SCAN, WRITE_SCAN, fails_naming, scan, text, workflows_copy};

const PROBES: [&str; 3] = ["probe-svc.yml", "probe-needs.yml", "probe-mise.yml"];

fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn scratch_repository(scratch: &Scratch) -> Result<PathBuf, Box<dyn std::error::Error>> {
    let root = scratch.0.join("repo");
    copy(&repository_root().join(".github/workflows"), &root.join(".github/workflows"))?;
    copy(&repository_root().join("qualification"), &root.join("qualification"))?;
    for probe in PROBES {
        fs::copy(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/job-trust/probes").join(probe), root.join(".github/workflows").join(probe))?;
    }
    Ok(root)
}

fn scan_of(test: &str, root: &Path) -> Result<Output, Box<dyn std::error::Error>> {
    scan(test, None, Some(&root.join(".github/workflows")))
}

fn named(report: &str, file: &str, job: &str) -> bool {
    report.contains(&format!("repository/{file}: {job}"))
}

fn assert_named(label: &str, output: &Output, file: &str, jobs: &[&str], clean: &[&str]) {
    let report = text(output);
    let needles: Vec<String> = jobs.iter().map(|job| format!("repository/{file}: {job}")).collect();
    fails_naming(label, output, &needles.iter().map(String::as_str).collect::<Vec<_>>());
    for job in clean {
        assert!(!named(&report, file, job), "{label}: {job} is clean and must not be reported:\n{report}");
    }
}

#[test]
fn a_service_or_container_image_is_repository_code_unless_it_is_reviewed_and_pinned() -> TestResult {
    let scratch = Scratch::new("round13-svc")?;
    let root = scratch_repository(&scratch)?;
    let clean = ["svc-pinned-and-reviewed"];
    assert_named("secret scan", &scan_of(SECRET_SCAN, &root)?, "probe-svc.yml", &["svc-secret-plumbing", "svc-secret-code"], &clean);
    assert_named("write scan", &scan_of(WRITE_SCAN, &root)?, "probe-svc.yml", &["svc-write-token-plumbing", "svc-container-plumbing", "svc-pinned-but-unlisted"], &clean);
    assert_named("token scan", &scan_of(TOKEN_SCAN, &root)?, "probe-svc.yml", &["svc-write-token-plumbing"], &clean);
    Ok(())
}

#[test]
fn a_consumer_of_a_credentialed_producer_is_reported_in_every_reference_form() -> TestResult {
    let scratch = Scratch::new("round13-needs")?;
    let root = scratch_repository(&scratch)?;
    let consumers = [
        "c-step-token", "c-job-token", "c-bracket-token", "c-quoted-close", "c-tojson-outputs", "c-tojson-needs", "c-dynamic-needs",
        "c-step-auth", "c-job-auth", "c-run-text", "c-with-input", "c-if-condition", "c-through-relay", "c-through-launder",
    ];
    assert_named("token scan", &scan_of(TOKEN_SCAN, &root)?, "probe-needs.yml", &consumers, &["c-clean"]);
    Ok(())
}

#[test]
fn a_release_mint_outside_the_recorded_release_job_is_repository_code() -> TestResult {
    let scratch = Scratch::new("round13-mint")?;
    let root = scratch_repository(&scratch)?;
    let output = scan_of(SECRET_SCAN, &root)?;
    assert_named("the mint of a probe workflow", &output, "probe-needs.yml", &["mint"], &["c-clean", "c-step-token"]);
    Ok(())
}

#[test]
fn a_release_workflow_under_another_name_or_with_another_job_id_does_not_keep_the_mint() -> TestResult {
    let scratch = Scratch::new("round13-mint-name")?;
    let root = scratch_repository(&scratch)?;
    let workflows = root.join(".github/workflows");
    let release = fs::read_to_string(workflows.join("release.yml"))?;
    fs::write(workflows.join("release-copy.yml"), &release)?;
    fs::write(workflows.join("release.yml"), release.replacen("\n  family:\n", "\n  family-renamed:\n", 1))?;
    let output = scan_of(SECRET_SCAN, &root)?;
    assert_named("a copy under another name", &output, "release-copy.yml", &["family"], &[]);
    assert_named("a job id that is not recorded", &output, "release.yml", &["family-renamed"], &[]);
    Ok(())
}

#[test]
fn an_artifact_or_an_extraction_in_the_workspace_makes_the_mise_action_repository_code() -> TestResult {
    let scratch = Scratch::new("round13-mise")?;
    let root = scratch_repository(&scratch)?;
    let output = scan_of(WRITE_SCAN, &root)?;
    assert_named("write scan", &output, "probe-mise.yml", &["mise-after-artifact", "mise-after-extract", "mise-after-checkout-control", "mise-after-config-artifact", "mise-after-dot-artifact", "mise-after-parent-artifact"], &["mise-isolated-after-artifact", "mise-after-dist-artifact"]);
    Ok(())
}

#[test]
fn a_changed_script_of_an_excepted_job_withdraws_the_exception() -> TestResult {
    let scratch = Scratch::new("round13-script")?;
    let root = scratch_repository(&scratch)?;
    for probe in PROBES {
        fs::remove_file(root.join(".github/workflows").join(probe))?;
    }
    let control = scan_of(WRITE_SCAN, &root)?;
    assert!(control.status.success(), "the unchanged copy must pass:\n{}", text(&control));
    let script = root.join("qualification/mbx-cache-roundtrip.sh");
    fs::write(&script, format!("{}\n: a change that keeps the job shape\n", fs::read_to_string(&script)?))?;
    let output = scan_of(WRITE_SCAN, &root)?;
    fails_naming("a changed mbx script", &output, &["mbx-cache-write-hosted"]);
    Ok(())
}

#[test]
fn the_mbx_qualification_jobs_keep_cargo_home_outside_the_workspace() -> TestResult {
    let workflow = crate::yaml_tree::document(&fs::read_to_string(repository_root().join(".github/workflows/qualification.yml"))?)?;
    let script = fs::read_to_string(repository_root().join("qualification/mbx-cache-roundtrip.sh"))?;
    let line = script.lines().find(|line| line.trim_start().starts_with("cargo-home)")).ok_or("cargo-home case")?;
    for name in ["CARGO_HOME=%s", "MISE_CARGO_HOME=%s"] {
        assert!(line.contains(name), "the cargo-home case must set {name}: {line}");
    }
    assert!(line.contains("$RUNNER_TEMP/") && !line.contains("GITHUB_WORKSPACE"), "{line}");
    for job in ["mbx-cache-write-hosted", "mbx-cache-read-hosted"] {
        let env = &workflow["jobs"][job]["env"];
        for name in ["CARGO_HOME", "MISE_CARGO_HOME"] {
            assert!(env[name].is_null(), "{job} must not set {name} inside the workspace: {}", env[name]);
        }
        let runs: Vec<&str> = workflow["jobs"][job]["steps"].as_array().ok_or("steps")?.iter().map(|step| step["run"].as_str().or_else(|| step["uses"].as_str()).unwrap_or_default()).collect();
        let checkout = runs.iter().position(|run| run.starts_with("actions/checkout@")).ok_or("checkout")?;
        let mover = runs.iter().position(|run| *run == "bash qualification/mbx-cache-roundtrip.sh cargo-home").ok_or("cargo-home step")?;
        let first_tool = runs.iter().position(|run| run.starts_with("jdx/mise-action@") || run.ends_with(" resolve")).ok_or("tool step")?;
        assert!(checkout < mover && mover < first_tool, "{job}: the cargo-home step must follow the checkout and precede every tool step: {runs:?}");
    }
    Ok(())
}

#[test]
fn an_uncredentialed_caller_inherits_taint_only_from_credential_bearing_local_callee_outputs() -> TestResult {
    let scratch = Scratch::new("round13-callee")?;
    let workflows = workflows_copy(&scratch)?;
    fs::write(
        workflows.join("callee.yml"),
        "name: Callee
on:
  workflow_call:
    outputs:
      leaked:
        value: ${{ jobs.mint.outputs.token }}
      safe:
        value: literal
permissions:
  contents: read
jobs:
  mint:
    permissions:
      contents: read
    outputs:
      token: ${{ steps.mint_step.outputs.token }}
    steps:
      - id: mint_step
        run: velnor-ci app-token --owner=acme
",
    )?;
    fs::write(
        workflows.join("caller.yml"),
        "name: Caller
on: push
permissions:
  contents: read
jobs:
  call:
    permissions:
      contents: read
    uses: ./.github/workflows/callee.yml
  remote:
    permissions:
      contents: read
    uses: org/repo/.github/workflows/ext.yml@0000000000000000000000000000000000000000
  consume_leaked:
    permissions:
      contents: read
    needs: call
    steps:
      - run: echo \"${{ needs.call.outputs.leaked }}\"
  consume_safe:
    permissions:
      contents: read
    needs: call
    steps:
      - run: echo \"${{ needs.call.outputs.safe }}\"
  consume_remote:
    permissions:
      contents: read
    needs: remote
    steps:
      - run: echo \"${{ needs.remote.outputs.x }}\"
",
    )?;
    let output = scan(TOKEN_SCAN, None, Some(&workflows))?;
    let report = text(&output);
    assert_named("local callee taint", &output, "caller.yml", &["consume_leaked"], &["call", "consume_safe", "remote", "consume_remote"]);
    assert!(report.contains("reads a credential-bearing output of call and runs repository code"), "{report}");
    assert!(!report.contains("repository/callee.yml"), "callee must be clean:\n{report}");
    Ok(())
}
