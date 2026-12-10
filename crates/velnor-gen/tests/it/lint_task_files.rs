// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_rust::LintFault;

use crate::facts::{TestResult, path};
use crate::lint_task_view::{fault_is, task_view, with_mise};
use crate::pipeline::workflow;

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
