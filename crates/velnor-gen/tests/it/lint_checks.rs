// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;

use velnor_gen::GenerateError;
use velnor_model::RepoView;
use velnor_rust::{DetectError, LintFault, Reason};

use crate::facts::{TestResult, path};
use crate::lint_lane::{MISE, repo, runs};
use crate::pipeline::workflow;

const JACTIONLINT: &str = "[[lint]]\nkind = 'jactionlint'\n";
const SCALE_SET: &str = "runner = 'ubuntu-26.04-scale-set'\n";

pub(crate) fn with_mise(config: &str, extra: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = repo(config)?;
    view.files
        .insert(path("mise.toml")?, format!("{MISE}{extra}").into_bytes());
    Ok(view)
}

fn tools(text: &str) -> String {
    format!(
        "[wrappers.cargo]\ncommand = \"mbx\"\nenv = {{ MBX_CARGO_SHIM_MODE = \"1\" }}\n\n[tools]\nrust = {{ version = \"1.99.1\", mr_boxington = true }}\nmr-boxington = \"v1.30.0\"\n\"aqua:nextest-rs/nextest/cargo-nextest\" = \"0.9.151\"\n{text}\n"
    )
}

fn replacing_tools(config: &str, text: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = repo(config)?;
    view.files
        .insert(path("mise.toml")?, tools(text).into_bytes());
    Ok(view)
}

pub(crate) fn refused(view: &RepoView, mention: &str) -> TestResult {
    let error = workflow(view).err().ok_or("accepted")?;
    assert!(error.to_string().contains(mention), "{mention}: {error}");
    Ok(())
}

pub(crate) fn refusal(view: &RepoView) -> Result<GenerateError, Box<dyn std::error::Error>> {
    let error = workflow(view).err().ok_or("accepted")?;
    Ok(*error
        .downcast::<GenerateError>()
        .map_err(|other| other.to_string())?)
}

pub(crate) fn fault_is(view: &RepoView, expected: impl Fn(&LintFault) -> bool) -> TestResult {
    match refusal(view)? {
        GenerateError::Detect(DetectError::Invalid {
            reason: Reason::Lint(found),
            ..
        }) => {
            assert!(expected(&found), "{found:?}");
            Ok(())
        }
        other => Err(format!("not a lint fault: {other:?}").into()),
    }
}

fn install_args(view: &RepoView, job: &str) -> Result<String, Box<dyn std::error::Error>> {
    let jobs = crate::yaml_tree::document(&workflow(view)?)?["jobs"].clone();
    Ok(jobs[job]["steps"][1]["with"]["install_args"]
        .as_str()
        .ok_or("no install_args")?
        .to_owned())
}

fn lock(entries: &[(&str, &str)]) -> Result<String, std::fmt::Error> {
    let mut text = "[[tools.mr-boxington]]\nversion = \"1.30.0\"\nspecifiers = [\"v1.30.0\"]\n\n[tools.mr-boxington.\"platforms.linux-x64\"]\nurl = \"https://tools.test/mbx\"\n\n".to_owned();
    for (name, version) in entries {
        write!(
            text,
            "[[tools.\"{name}\"]]\nversion = \"{version}\"\n\n[tools.\"{name}\".\"platforms.linux-x64\"]\nurl = \"https://tools.test/{name}\"\n\n"
        )?;
    }
    Ok(text)
}

#[test]
fn a_lint_tool_filtered_out_by_os_on_the_runner_is_refused() -> TestResult {
    let config = format!("{SCALE_SET}{JACTIONLINT}");
    let other_os = replacing_tools(
        &config,
        "jactionlint = { version = \"2.4.0\", os = [\"macos\"] }\n",
    )?;
    refused(&other_os, "filtered out by os")?;
    let this_os = replacing_tools(
        &config,
        "jactionlint = { version = \"2.4.0\", os = [\"linux\"] }\n",
    )?;
    assert_eq!(install_args(&this_os, "lint-jactionlint")?, "jactionlint");
    Ok(())
}

#[test]
fn a_shellcheck_filtered_out_on_the_runner_is_not_installed() -> TestResult {
    let view = replacing_tools(
        &format!("{SCALE_SET}{JACTIONLINT}"),
        "jactionlint = \"2.4.0\"\nshellcheck = { version = \"0.11.0\", os = [\"macos\"] }\n",
    )?;
    assert_eq!(install_args(&view, "lint-jactionlint")?, "jactionlint");
    let jobs = crate::yaml_tree::document(&workflow(&view)?)?["jobs"].clone();
    assert!(runs(&jobs["lint-jactionlint"])[0].ends_with("--shellcheck="));
    Ok(())
}

#[test]
fn a_lint_tool_name_that_matches_two_configured_tools_is_refused_until_it_is_qualified()
-> TestResult {
    let both = "\"aqua:o/t/jactionlint\" = \"2.4.0\"\n\"ubi:o/jactionlint\" = \"2.4.0\"\n";
    refused(
        &replacing_tools(&format!("{SCALE_SET}{JACTIONLINT}"), both)?,
        "name one of them in full",
    )?;
    let task = "[[lint]]\nkind = 'mise-task'\ntask = 'check'\ntools = ['ubi:o/jactionlint']\n";
    let mut view = replacing_tools(&format!("{SCALE_SET}{task}"), both)?;
    view.files.insert(
        path("mise.toml")?,
        format!("{}\n[tasks.check]\nrun = \"true\"\n", tools(both)).into_bytes(),
    );
    assert_eq!(install_args(&view, "lint-check")?, "ubi:o/jactionlint");
    Ok(())
}

#[test]
fn a_mise_task_that_no_task_table_or_task_file_defines_is_refused() -> TestResult {
    let typo = "[[lint]]\nkind = 'mise-task'\ntask = 'chek'\n";
    fault_is(
        &with_mise(typo, "")?,
        |f| matches!(f, LintFault::TaskMissing(task) if task == "chek"),
    )?;
    let known = "[[lint]]\nkind = 'mise-task'\ntask = 'docs:lint'\n";
    fault_is(
        &with_mise(known, "")?,
        |f| matches!(f, LintFault::TaskMissing(task) if task == "docs:lint"),
    )?;
    let mut view = with_mise(known, "")?;
    view.tracked_paths.insert(path("mise-tasks/docs/lint.sh")?);
    view.executables.insert(path("mise-tasks/docs/lint.sh")?);
    workflow(&view)?;
    let toml = "[[lint]]\nkind = 'mise-task'\ntask = 'check'\n";
    workflow(&with_mise(toml, "")?)?;
    Ok(())
}

#[test]
fn a_mise_task_named_by_a_tracked_file_path_is_accepted_and_an_untracked_path_is_refused()
-> TestResult {
    let config = "[[lint]]\nkind = 'mise-task'\ntask = './scripts/lint.ts'\n";
    fault_is(
        &with_mise(config, "")?,
        |f| matches!(f, LintFault::TaskMissing(task) if task == "./scripts/lint.ts"),
    )?;
    let mut view = with_mise(config, "")?;
    view.tracked_paths.insert(path("scripts/lint.ts")?);
    view.executables.insert(path("scripts/lint.ts")?);
    workflow(&view)?;
    let mut elsewhere = with_mise(config, "")?;
    elsewhere.tracked_paths.insert(path("scripts/other.ts")?);
    fault_is(&elsewhere, |f| matches!(f, LintFault::TaskMissing(_)))?;
    let escaping = "[[lint]]\nkind = 'mise-task'\ntask = './scripts/../scripts/lint.ts'\n";
    let mut view = with_mise(escaping, "")?;
    view.tracked_paths.insert(path("scripts/lint.ts")?);
    view.executables.insert(path("scripts/lint.ts")?);
    fault_is(&view, |f| matches!(f, LintFault::TaskMissing(_)))?;
    Ok(())
}

#[test]
fn an_explicit_task_path_that_is_a_symlink_or_a_gitlink_is_refused() -> TestResult {
    let config = "[[lint]]\nkind = 'mise-task'\ntask = './scripts/lint.ts'\n";
    let target = path("scripts/lint.ts")?;
    let mut regular = with_mise(config, "")?;
    regular.tracked_paths.insert(target.clone());
    regular.executables.insert(target.clone());
    workflow(&regular)?;
    let mut symlink = with_mise(config, "")?;
    symlink.tracked_paths.insert(target.clone());
    symlink.executables.insert(target.clone());
    symlink.symlinks.insert(target.clone());
    fault_is(&symlink, |f| matches!(f, LintFault::TaskFileSymlink { .. }))?;
    let mut gitlink = with_mise(config, "")?;
    gitlink.tracked_paths.insert(target.clone());
    gitlink.executables.insert(target.clone());
    gitlink.gitlinks.insert(target);
    fault_is(&gitlink, |f| {
        matches!(f, LintFault::TaskFileSubmodule { .. })
    })?;
    Ok(())
}

#[test]
fn an_explicit_task_path_must_be_executable() -> TestResult {
    let config = "[[lint]]\nkind = 'mise-task'\ntask = './scripts/lint.ts'\n";
    let target = path("scripts/lint.ts")?;
    let mut plain = with_mise(config, "")?;
    plain.tracked_paths.insert(target.clone());
    fault_is(&plain, |f| {
        matches!(f, LintFault::TaskFileNotExecutable { .. })
    })?;
    plain.executables.insert(target);
    workflow(&plain)?;
    Ok(())
}

#[test]
fn a_symlink_or_gitlink_in_a_task_folder_is_refused_under_every_name_of_the_path() -> TestResult {
    let target = path("mise-tasks/lint.ts")?;
    for task in ["lint", "lint.ts", "./mise-tasks/lint.ts"] {
        let config = format!("[[lint]]\nkind = 'mise-task'\ntask = '{task}'\n");
        let mut regular = with_mise(&config, "")?;
        regular.tracked_paths.insert(target.clone());
        regular.executables.insert(target.clone());
        workflow(&regular)?;
        let mut symlink = regular.clone();
        symlink.symlinks.insert(target.clone());
        fault_is(
            &symlink,
            |f| matches!(f, LintFault::TaskFileSymlink { task: found, .. } if found == task),
        )?;
        let mut gitlink = regular.clone();
        gitlink.gitlinks.insert(target.clone());
        fault_is(
            &gitlink,
            |f| matches!(f, LintFault::TaskFileSubmodule { task: found, .. } if found == task),
        )?;
    }
    Ok(())
}

pub(crate) fn task_view(
    task: &str,
    files: &[(&str, bool)],
) -> Result<RepoView, Box<dyn std::error::Error>> {
    let config = format!("[[lint]]\nkind = 'mise-task'\ntask = '{task}'\n");
    let mut view = with_mise(&config, "")?;
    for (file, executable) in files {
        view.tracked_paths.insert(path(file)?);
        if *executable {
            view.executables.insert(path(file)?);
        }
    }
    Ok(view)
}

#[test]
fn a_task_name_is_refused_when_any_file_that_provides_it_is_linked() -> TestResult {
    for (provider, sibling) in [
        ("mise-tasks/lint.sh", "mise-tasks/lint.ts"),
        (".mise/tasks/lint.sh", "mise-tasks/lint.ts"),
    ] {
        let mut view = task_view("lint", &[(provider, true), (sibling, true)])?;
        workflow(&view)?;
        view.symlinks.insert(path(sibling)?);
        fault_is(&view, |f| matches!(f, LintFault::TaskFileSymlink { .. }))?;
        view.symlinks.clear();
        view.gitlinks.insert(path(sibling)?);
        fault_is(&view, |f| matches!(f, LintFault::TaskFileSubmodule { .. }))?;
    }
    Ok(())
}

#[test]
fn an_extensionless_task_file_does_not_hide_a_linked_sibling_of_the_same_name() -> TestResult {
    let mut view = task_view(
        "lint",
        &[("mise-tasks/lint", true), ("mise-tasks/lint.ts", true)],
    )?;
    workflow(&view)?;
    view.symlinks.insert(path("mise-tasks/lint.ts")?);
    fault_is(&view, |f| matches!(f, LintFault::TaskFileSymlink { .. }))?;
    Ok(())
}

#[test]
fn a_task_folder_file_that_is_not_executable_is_skipped_by_mise_and_so_provides_nothing()
-> TestResult {
    for (task, files) in [
        ("lint", vec![("mise-tasks/lint.ts", false)]),
        ("lint.ts", vec![("mise-tasks/lint.ts", false)]),
    ] {
        let view = task_view(task, &files)?;
        fault_is(
            &view,
            |f| matches!(f, LintFault::TaskMissing(found) if found == task),
        )?;
    }
    workflow(&task_view(
        "lint",
        &[("mise-tasks/lint.sh", true), ("mise-tasks/lint.ts", false)],
    )?)?;
    workflow(&task_view("check", &[("mise-tasks/check", false)])?)?;
    Ok(())
}

#[test]
fn a_task_file_below_a_gitlink_is_refused_whatever_the_view_lists() -> TestResult {
    let mut view = task_view(
        "./vendor/sub/scripts/lint.ts",
        &[("vendor/sub/scripts/lint.ts", true)],
    )?;
    workflow(&view)?;
    view.gitlinks.insert(path("vendor/sub")?);
    fault_is(&view, |f| matches!(f, LintFault::TaskFileSubmodule { .. }))?;
    let mut folder = task_view("lint", &[("vendor/sub/mise-tasks/lint.ts", true)])?;
    folder.gitlinks.insert(path("vendor/sub")?);
    fault_is(
        &folder,
        |f| matches!(f, LintFault::TaskMissing(task) if task == "lint"),
    )?;
    Ok(())
}

#[test]
fn a_task_that_uses_a_tool_lint_tools_omits_is_refused_even_through_depends() -> TestResult {
    let pins = "jq = \"1.8.1\"\njactionlint = \"2.4.0\"\n";
    let tasks = "\n[tasks.base]\nrun = \"true\"\ntools = { jq = \"1.8.1\" }\n\n[tasks.check]\nrun = \"true\"\ndepends = [\"base\"]\n";
    let omitted = "[[lint]]\nkind = 'mise-task'\ntask = 'check'\ntools = ['jactionlint']\n";
    let mut view = replacing_tools(omitted, pins)?;
    view.files.insert(
        path("mise.toml")?,
        format!("{}{tasks}", tools(pins)).into_bytes(),
    );
    fault_is(
        &view,
        |f| matches!(f, LintFault::TaskToolUndeclared { tool, .. } if tool == "jq"),
    )?;
    let named = "[[lint]]\nkind = 'mise-task'\ntask = 'check'\ntools = ['jq']\n";
    let mut view = replacing_tools(named, pins)?;
    view.files.insert(
        path("mise.toml")?,
        format!("{}{tasks}", tools(pins)).into_bytes(),
    );
    assert_eq!(install_args(&view, "lint-check")?, "jq");
    Ok(())
}

#[test]
fn jactionlint_with_github_script_steps_needs_a_pinned_node_and_installs_it() -> TestResult {
    let workflow_file = path(".github/workflows/ci.yml")?;
    let script = b"jobs:\n  a:\n    steps:\n      - uses: actions/github-script@3a2844b7e9c422d3c10d287c895573f7108da1b3\n".to_vec();
    let config = format!("{SCALE_SET}{JACTIONLINT}");
    let mut without = replacing_tools(&config, "jactionlint = \"2.4.0\"\n")?;
    without.files.insert(workflow_file.clone(), script.clone());
    refused(&without, "node")?;
    let pins = "jactionlint = \"2.4.0\"\nnode = \"24.11.0\"\n";
    let mut with = replacing_tools(&config, pins)?;
    with.files.insert(workflow_file, script);
    assert_eq!(install_args(&with, "lint-jactionlint")?, "jactionlint node");
    Ok(())
}

#[test]
fn a_repository_without_github_script_steps_needs_no_node() -> TestResult {
    let view = replacing_tools(
        &format!("{SCALE_SET}{JACTIONLINT}"),
        "jactionlint = \"2.4.0\"\n",
    )?;
    assert_eq!(install_args(&view, "lint-jactionlint")?, "jactionlint");
    Ok(())
}

#[test]
fn a_lint_pin_that_mise_lock_holds_at_another_version_is_refused() -> TestResult {
    let config = format!("{SCALE_SET}{JACTIONLINT}");
    let mut view = replacing_tools(&config, "jactionlint = \"2.4.0\"\n")?;
    view.files.insert(
        path("mise.lock")?,
        lock(&[
            ("aqua:nextest-rs/nextest/cargo-nextest", "0.9.151"),
            ("jactionlint", "2.3.0"),
        ])?
        .into_bytes(),
    );
    view.tracked_paths.insert(path("mise.lock")?);
    refused(&view, "no entry for jactionlint at 2.4.0")?;
    view.files.insert(
        path("mise.lock")?,
        lock(&[
            ("aqua:nextest-rs/nextest/cargo-nextest", "0.9.151"),
            ("jactionlint", "2.4.0"),
        ])?
        .into_bytes(),
    );
    workflow(&view)?;
    Ok(())
}

#[test]
fn a_lint_job_runs_on_every_ready_pull_request_even_when_ci_is_label_gated() -> TestResult {
    let mut view = crate::base_save::pinned("0.1.89", &format!("pr_ci = 'label'\n{JACTIONLINT}"))?;
    view.files
        .insert(path("mise.toml")?, MISE.as_bytes().to_vec());
    let jobs = crate::yaml_tree::document(&workflow(&view)?)?["jobs"].clone();
    let condition = jobs["lint-jactionlint"]["if"]
        .as_str()
        .ok_or("no condition")?;
    assert!(
        condition.contains("pull_request.draft != true"),
        "{condition}"
    );
    assert!(!condition.contains("pull_request.labels"), "{condition}");
    Ok(())
}
