// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

use serde_json::{Value, json};
use velnor_model::{MISE_BINARIES, seal};

use crate::golden::samples;
use crate::io_git::git;
use crate::release_symlink::{Scratch, copy_tree};
use crate::yaml_tree::document;

type TestResult = Result<(), Box<dyn Error>>;

const WORKFLOW: &str = ".github/workflows/update-formula.yml";
const CHECK_WORKFLOW: &str = ".github/workflows/formula-check.yml";
const WORKFLOWS: [&str; 2] = [WORKFLOW, CHECK_WORKFLOW];
const CONFIG: &str = ".velnor/homebrew.toml";
const ORIGIN: &str = "https://github.com/acme/widget-tap.git";
const SHELL: &str = "/bin/sh";

fn checkout(name: &str, origin: &str) -> Result<Scratch, Box<dyn Error>> {
    let repo = Scratch(
        std::env::temp_dir().join(format!("velnor-gen-homebrew-{name}-{}", std::process::id())),
    );
    fs::remove_dir_all(&repo.0).ok();
    copy_tree(&samples().join("homebrew-tap/view"), &repo.0)?;
    git(&repo.0, &["init", "--quiet"])?;
    git(&repo.0, &["remote", "add", "origin", origin])?;
    git(&repo.0, &["add", "--all"])?;
    Ok(repo)
}

fn velnor_gen(repo: &Path, command: &str) -> Result<Output, Box<dyn Error>> {
    Ok(Command::new(env!("CARGO_BIN_EXE_velnor-gen"))
        .args(["--root", ".", command])
        .current_dir(repo)
        .env("PATH", "/usr/bin:/bin")
        .output()?)
}

fn generate(repo: &Scratch) -> TestResult {
    let output = velnor_gen(&repo.0, "generate")?;
    assert_eq!(output.status.code(), Some(0));
    Ok(())
}

fn generated(repo: &Scratch) -> Result<String, Box<dyn Error>> {
    generate(repo)?;
    Ok(fs::read_to_string(repo.0.join(WORKFLOW))?)
}

fn generated_check(repo: &Scratch) -> Result<String, Box<dyn Error>> {
    generate(repo)?;
    Ok(fs::read_to_string(repo.0.join(CHECK_WORKFLOW))?)
}

fn steps(workflow: &Value) -> &[Value] {
    steps_of(workflow, "update")
}

fn steps_of<'a>(workflow: &'a Value, job: &str) -> &'a [Value] {
    workflow["jobs"][job]["steps"]
        .as_array()
        .map_or(&[], Vec::as_slice)
}

fn position(steps: &[Value], prefix: &str) -> Result<usize, String> {
    steps
        .iter()
        .position(|step| {
            step["name"]
                .as_str()
                .is_some_and(|name| name.starts_with(prefix))
        })
        .ok_or_else(|| format!("no step named {prefix:?}"))
}

#[test]
fn cli_generates_in_a_real_checkout() -> TestResult {
    let repo = checkout("generate", ORIGIN)?;
    let text = generated(&repo)?;
    let workflow = document(&text)?;
    assert_eq!(workflow["name"], "Update formulas");
    assert_eq!(
        workflow["on"]["schedule"],
        json!([{ "cron": "17 */6 * * *" }])
    );
    let input = |description: &str| json!({ "description": description, "required": false, "type": "string" });
    assert_eq!(
        workflow["on"]["workflow_dispatch"]["inputs"],
        json!({
            "formula": input("The formula to update; empty updates every formula and cask"),
            "cask": input("The cask to update; empty updates every formula and cask"),
            "tag": input("The tag of the release to publish; empty takes the newest release of the tag form"),
        })
    );
    assert_eq!(
        workflow["on"].as_object().map(serde_json::Map::len),
        Some(2)
    );
    assert_eq!(workflow["permissions"], json!({}));
    assert_eq!(
        workflow["concurrency"],
        json!({
            "group": "${{ inputs.formula && format('update-formula-formula-{0}', inputs.formula) || inputs.cask && format('update-formula-cask-{0}', inputs.cask) || 'update-formula-batch' }}",
            "cancel-in-progress": false,
            "queue": "max",
        })
    );
    assert_eq!(
        workflow["jobs"].as_object().map(serde_json::Map::len),
        Some(3)
    );
    assert!(workflow["jobs"]["propose"].is_object());
    assert!(workflow["jobs"]["keep-alive"].is_object());
    let job = &workflow["jobs"]["update"];
    assert!(job.get("concurrency").is_none());
    assert_eq!(
        job["permissions"],
        json!({ "contents": "read", "attestations": "read" })
    );
    assert_eq!(job["runs-on"], "ubuntu-26.04");
    assert_eq!(job["timeout-minutes"], 30);
    assert_eq!(
        job["if"],
        "${{ github.ref == format('refs/heads/{0}', github.event.repository.default_branch) }}"
    );
    let check_workflow = document(&generated_check(&repo)?)?;
    assert_eq!(check_workflow["name"], "Check formulas");
    assert_eq!(check_workflow["on"], json!({ "pull_request": {} }));
    assert_eq!(check_workflow["permissions"], json!({}));
    assert_eq!(
        check_workflow["concurrency"],
        json!({
            "group": "formula-check-${{ github.event.pull_request.number }}",
            "cancel-in-progress": true,
        })
    );
    let check_job = &check_workflow["jobs"]["formula-checks"];
    assert_eq!(check_job["name"], "Formula checks");
    assert_eq!(check_job["runs-on"], "ubuntu-26.04");
    assert_eq!(check_job["timeout-minutes"], 30);
    assert_eq!(
        check_job["permissions"],
        json!({ "contents": "read", "attestations": "read" })
    );
    Ok(())
}

#[test]
fn the_update_job_guards_the_ref_then_installs_its_tools_and_only_then_checks_out() -> TestResult {
    let repo = checkout("steps", ORIGIN)?;
    let workflow = document(&generated(&repo)?)?;
    let steps = steps(&workflow);
    let order = [
        position(steps, "Check the dispatch ref")?,
        position(steps, "Install velnor-ci ")?,
        position(steps, "Install gh@")?,
        position(steps, "Check out")?,
    ];
    assert!(order.windows(2).all(|pair| pair[0] < pair[1]), "{order:?}");
    let guard = &steps[order[0]];
    assert_eq!(
        guard["env"],
        json!({ "DEFAULT_BRANCH": "${{ github.event.repository.default_branch }}" })
    );
    let checkout = &steps[order[3]];
    assert_eq!(checkout["with"]["ref"], "${{ github.sha }}");
    assert_eq!(checkout["with"]["persist-credentials"], false);
    assert_eq!(checkout["with"]["fetch-depth"], 1);
    Ok(())
}

#[test]
fn the_case_sensitive_shell_guard_is_the_first_step_of_the_job() -> TestResult {
    let repo = checkout("first-step", ORIGIN)?;
    let workflow = document(&generated(&repo)?)?;
    let first = steps(&workflow).first().ok_or("the job has no steps")?;
    assert_eq!(first["name"], "Check the dispatch ref");
    assert_eq!(
        first["run"],
        "test \"$GITHUB_REF\" = \"refs/heads/$DEFAULT_BRANCH\""
    );
    assert!(first.get("uses").is_none());
    Ok(())
}

#[test]
fn the_tool_install_carries_the_linux_digest_of_the_mise_it_pins() -> TestResult {
    let repo = checkout("digest", ORIGIN)?;
    let update = document(&generated(&repo)?)?;
    let check = document(&generated_check(&repo)?)?;
    for steps in [steps(&update), steps_of(&check, "formula-checks")] {
        let install = &steps[position(steps, "Install gh@")?];
        let version = install["with"]["version"].as_str().ok_or("no version")?;
        let binary = MISE_BINARIES
            .iter()
            .find(|binary| binary.version == version)
            .ok_or("the pinned mise has no digest row")?;
        let (_, digest) = binary
            .sha256
            .iter()
            .find(|(platform, _)| *platform == "Linux-X64")
            .ok_or("no Linux-X64 digest")?;
        assert_eq!(install["with"]["sha256"], *digest);
    }
    Ok(())
}

#[test]
fn the_ref_guard_passes_on_the_default_branch_and_fails_on_a_case_only_mismatch() -> TestResult {
    let repo = checkout("guard", ORIGIN)?;
    let workflow = document(&generated(&repo)?)?;
    let steps = steps(&workflow);
    let script = steps[position(steps, "Check the dispatch ref")?]["run"]
        .as_str()
        .ok_or("the guard has no script")?;
    let run = |reference: &str| -> Result<Option<i32>, Box<dyn Error>> {
        Ok(Command::new(SHELL)
            .args(["-c", script])
            .env_clear()
            .env("GITHUB_REF", reference)
            .env("DEFAULT_BRANCH", "main")
            .status()?
            .code())
    };
    assert_eq!(run("refs/heads/main")?, Some(0));
    assert_eq!(run("refs/heads/Main")?, Some(1));
    Ok(())
}

#[test]
fn the_workflow_does_not_depend_on_the_repository_name_or_owner() -> TestResult {
    let first = checkout("owner-a", ORIGIN)?;
    let second = checkout(
        "owner-b",
        "https://github.com/other-owner/homebrew-other.git",
    )?;
    assert_eq!(generated(&first)?, generated(&second)?);
    assert_eq!(generated_check(&first)?, generated_check(&second)?);
    Ok(())
}

#[test]
fn check_accepts_the_generated_workflow_and_leaves_it_untouched() -> TestResult {
    let repo = checkout("check", ORIGIN)?;
    let before_update = generated(&repo)?;
    let before_check = generated_check(&repo)?;
    git(&repo.0, &["add", "--all"])?;
    let output = velnor_gen(&repo.0, "check")?;
    assert_eq!(output.status.code(), Some(0));
    let combined = output_of(&output);
    for path in WORKFLOWS {
        assert!(!combined.contains(path), "{path}: {combined}");
    }
    assert_eq!(fs::read_to_string(repo.0.join(WORKFLOW))?, before_update);
    assert_eq!(
        fs::read_to_string(repo.0.join(CHECK_WORKFLOW))?,
        before_check
    );
    Ok(())
}

fn output_of(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}

fn refuses_and_keeps(name: &str, committed: &[u8]) -> TestResult {
    for (index, workflow) in WORKFLOWS.iter().enumerate() {
        let repo = checkout(&format!("{name}-{index}"), ORIGIN)?;
        fs::create_dir_all(repo.0.join(".github/workflows"))?;
        fs::write(repo.0.join(workflow), committed)?;
        git(&repo.0, &["add", "--all"])?;
        let generate = velnor_gen(&repo.0, "generate")?;
        assert_eq!(generate.status.code(), Some(2));
        assert!(output_of(&generate).contains(workflow));
        let check = velnor_gen(&repo.0, "check")?;
        assert_ne!(check.status.code(), Some(0));
        assert!(output_of(&check).contains(workflow));
        assert_eq!(fs::read(repo.0.join(workflow))?, committed);
    }
    Ok(())
}

#[test]
fn a_hand_written_destination_is_refused_and_left_untouched() -> TestResult {
    refuses_and_keeps("hand-written", b"name: mine\n")
}

#[test]
fn a_destination_sealed_under_another_header_is_refused_and_left_untouched() -> TestResult {
    let foreign = seal(
        "# Generated by velnor-gen. Change something else and run `velnor-gen generate`.\n",
        "name: Other\n",
    );
    refuses_and_keeps("foreign-seal", foreign.as_bytes())
}

#[test]
fn a_config_deleted_only_in_the_worktree_fails_and_keeps_the_workflow() -> TestResult {
    let repo = checkout("worktree-deletion", ORIGIN)?;
    let before_update = generated(&repo)?;
    let before_check = generated_check(&repo)?;
    git(&repo.0, &["add", "--all"])?;
    fs::remove_file(repo.0.join(CONFIG))?;
    let output = velnor_gen(&repo.0, "generate")?;
    assert_eq!(output.status.code(), Some(2));
    assert!(output_of(&output).contains(CONFIG));
    assert_eq!(fs::read_to_string(repo.0.join(WORKFLOW))?, before_update);
    assert_eq!(
        fs::read_to_string(repo.0.join(CHECK_WORKFLOW))?,
        before_check
    );
    Ok(())
}

#[test]
fn a_staged_deletion_of_the_config_removes_the_stale_workflow() -> TestResult {
    let repo = checkout("staged-deletion", ORIGIN)?;
    generate(&repo)?;
    git(&repo.0, &["add", "--all"])?;
    fs::remove_file(repo.0.join(CONFIG))?;
    git(&repo.0, &["add", "--all"])?;
    assert_eq!(velnor_gen(&repo.0, "generate")?.status.code(), Some(0));
    for path in WORKFLOWS {
        assert!(!repo.0.join(path).exists(), "{path} still exists");
    }
    Ok(())
}
