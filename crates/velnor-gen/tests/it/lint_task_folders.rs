// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_rust::LintFault;

use crate::facts::{TestResult, path};
use crate::lint_task_view::{edge_view, executable, fault_is, task_view, with_mise};
use crate::pipeline::workflow;

#[test]
fn a_symlink_or_gitlink_on_the_task_folder_path_or_above_it_is_refused_for_every_lint_task()
-> TestResult {
    for link in [
        "mise-tasks",
        ".config/mise",
        ".config/mise/tasks",
        "mise",
        ".mise",
    ] {
        let mut symlink = task_view("check", &[])?;
        symlink.tracked_paths.insert(path(link)?);
        symlink.symlinks.insert(path(link)?);
        fault_is(&symlink, |f| {
            matches!(
                f,
                LintFault::TaskFolderLink {
                    kind: "symlink",
                    ..
                }
            )
        })?;
        let mut gitlink = task_view("check", &[])?;
        gitlink.tracked_paths.insert(path(link)?);
        gitlink.gitlinks.insert(path(link)?);
        fault_is(&gitlink, |f| {
            matches!(
                f,
                LintFault::TaskFolderLink {
                    kind: "submodule",
                    ..
                }
            )
        })?;
    }
    Ok(())
}

#[test]
fn a_symlink_or_gitlink_at_or_below_a_task_folder_refuses_every_task_that_is_not_a_file_path()
-> TestResult {
    let declared = "\n[tasks.\"directory:x\"]\nrun = \"true\"\n";
    for link in ["mise-tasks/dir", "mise-tasks/sub/inner", ".mise/tasks/dir"] {
        for task in ["check", "dir:x", "directory:x", "sub:inner:x", "lint"] {
            let config = format!("[[lint]]\nkind = 'mise-task'\ntask = '{task}'\n");
            let mut symlink = with_mise(&config, declared)?;
            symlink.tracked_paths.insert(path(link)?);
            symlink.symlinks.insert(path(link)?);
            fault_is(&symlink, |f| {
                matches!(
                    f,
                    LintFault::TaskFolderLink {
                        kind: "symlink",
                        ..
                    }
                )
            })?;
            let mut gitlink = with_mise(&config, declared)?;
            gitlink.tracked_paths.insert(path(link)?);
            gitlink.gitlinks.insert(path(link)?);
            fault_is(&gitlink, |f| {
                matches!(
                    f,
                    LintFault::TaskFolderLink {
                        kind: "submodule",
                        ..
                    }
                )
            })?;
        }
    }
    Ok(())
}

#[test]
fn a_link_outside_every_task_folder_and_a_file_path_task_are_not_refused() -> TestResult {
    let declared = "\n[tasks.check]\nrun = \"true\"\n";
    for (link, task) in [
        ("mise-tasks/dir", "./scripts/lint.ts"),
        ("scripts/x", "check"),
        ("mise-tasks-not/x", "check"),
        ("docs/mise/tasks", "check"),
    ] {
        let config = format!("[[lint]]\nkind = 'mise-task'\ntask = '{task}'\n");
        let mut view = with_mise(&config, declared)?;
        executable(&mut view, "scripts/lint.ts")?;
        view.tracked_paths.insert(path(link)?);
        view.symlinks.insert(path(link)?);
        workflow(&view).map_err(|error| format!("symlink {link} for {task}: {error}"))?;
        view.symlinks.clear();
        view.gitlinks.insert(path(link)?);
        workflow(&view).map_err(|error| format!("gitlink {link} for {task}: {error}"))?;
    }
    Ok(())
}

#[test]
fn a_link_under_a_task_folder_could_define_any_task_through_a_toml_it_points_at() -> TestResult {
    let mut view = task_view("lint", &[("mise-tasks/lint", true)])?;
    workflow(&view)?;
    view.tracked_paths.insert(path("mise-tasks/shared")?);
    view.symlinks.insert(path("mise-tasks/shared")?);
    fault_is(
        &view,
        |f| matches!(f, LintFault::TaskFolderLink { task, .. } if task == "lint"),
    )
}

#[test]
fn a_colon_in_a_task_folder_entry_name_is_harmless_until_a_link_sits_beside_it() -> TestResult {
    for name in [
        "mise-tasks/dir:x",
        "mise-tasks/a:b/c",
        ".mise/tasks/x:y.sh",
        "mise-tasks/a/b:c",
    ] {
        workflow(&task_view("check", &[(name, true)])?)
            .map_err(|error| format!("{name}: {error}"))?;
    }
    let mut shadowed = task_view("dir:x", &[("mise-tasks/dir:x", true)])?;
    workflow(&shadowed)?;
    shadowed.tracked_paths.insert(path("mise-tasks/dir")?);
    shadowed.symlinks.insert(path("mise-tasks/dir")?);
    fault_is(&shadowed, |f| matches!(f, LintFault::TaskFolderLink { .. }))
}

#[test]
fn a_task_folder_file_that_is_not_executable_does_not_clash_with_a_table() -> TestResult {
    workflow(&task_view("check", &[("mise-tasks/check", false)])?)?;
    fault_is(&task_view("check", &[("mise-tasks/check", true)])?, |f| {
        matches!(f, LintFault::TaskDefinedTwice { .. })
    })
}

#[test]
fn a_toml_file_in_a_task_folder_is_task_definitions_whatever_its_mode() -> TestResult {
    for (file, executable) in [
        ("mise-tasks/lint.toml", false),
        ("mise-tasks/lint.toml", true),
        ("mise-tasks/sub/x.toml", false),
        (".config/mise/tasks/y.toml", false),
        (".mise/tasks/z.toml", true),
    ] {
        for task in ["check", "lint"] {
            let view = task_view(task, &[(file, executable)])?;
            fault_is(
                &view,
                |f| matches!(f, LintFault::TaskFolderToml { path, .. } if path == file),
            )
            .map_err(|error| format!("{file} for {task}: {error}"))?;
        }
    }
    let mut explicit = task_view("./scripts/lint.ts", &[("scripts/lint.ts", true)])?;
    explicit.tracked_paths.insert(path("mise-tasks/lint.toml")?);
    workflow(&explicit)?;
    let outside = task_view(
        "check",
        &[("scripts/x.toml", false), ("mise-tasks-not/x.toml", false)],
    )?;
    workflow(&outside)?;
    Ok(())
}

#[test]
fn a_default_file_provides_the_task_named_after_its_folder() -> TestResult {
    for file in ["mise-tasks/check/_default", "mise-tasks/check/_default.sh"] {
        fault_is(
            &task_view("check", &[(file, true)])?,
            |f| matches!(f, LintFault::TaskDefinedTwice { task, .. } if task == "check"),
        )?;
    }
    let config = "[[lint]]\nkind = 'mise-task'\ntask = 'lint'\n";
    let mut alone = with_mise(config, "")?;
    executable(&mut alone, "mise-tasks/lint/_default")?;
    workflow(&alone)?;
    let mut linked = with_mise(config, "")?;
    linked
        .tracked_paths
        .insert(path("mise-tasks/lint/_default")?);
    linked.symlinks.insert(path("mise-tasks/lint/_default")?);
    fault_is(&linked, |f| matches!(f, LintFault::TaskFileSymlink { .. }))?;
    let mut dependency =
        edge_view("run = \"true\"\ndepends = [\"gen\"]\n\n[tasks.gen]\nrun = \"true\"\n")?;
    workflow(&dependency)?;
    executable(&mut dependency, "mise-tasks/gen/_default")?;
    fault_is(
        &dependency,
        |f| matches!(f, LintFault::TaskDefinedTwice { task, .. } if task == "gen"),
    )
}

#[test]
fn a_provider_path_with_a_filter_attribute_is_refused() -> TestResult {
    for (task, file) in [
        ("lint", "mise-tasks/lint.ts"),
        ("lint.ts", "mise-tasks/lint.ts"),
        ("./mise-tasks/lint.ts", "mise-tasks/lint.ts"),
        ("./scripts/lint.ts", "scripts/lint.ts"),
    ] {
        let mut view = task_view(task, &[(file, true)])?;
        workflow(&view)?;
        view.filtered.insert(path(file)?);
        fault_is(&view, |f| matches!(f, LintFault::TaskFileFiltered { .. }))?;
    }
    let mut unrelated = task_view("lint", &[("mise-tasks/lint.ts", true)])?;
    unrelated.filtered.insert(path("docs/model.bin")?);
    workflow(&unrelated)?;
    Ok(())
}

#[test]
fn a_lint_name_defined_in_a_mise_table_and_by_a_task_folder_file_is_refused_as_defined_twice()
-> TestResult {
    for provider in ["mise-tasks/check", "mise-tasks/check.ts"] {
        fault_is(&task_view("check", &[(provider, true)])?, |f| {
            matches!(f, LintFault::TaskDefinedTwice { .. })
        })?;
    }
    let mut linked = task_view("check", &[("mise-tasks/check.sh", true)])?;
    linked.symlinks.insert(path("mise-tasks/check.sh")?);
    fault_is(&linked, |f| matches!(f, LintFault::TaskFileSymlink { .. }))?;
    workflow(&task_view("check", &[("scripts/check", true)])?)?;
    Ok(())
}

#[test]
fn an_explicit_task_path_below_a_gitlink_is_a_submodule_fault_although_the_index_does_not_list_it()
-> TestResult {
    let mut view = task_view("./vendor/sub/scripts/lint.ts", &[])?;
    view.gitlinks.insert(path("vendor/sub")?);
    view.tracked_paths.insert(path("vendor/sub")?);
    fault_is(&view, |f| matches!(f, LintFault::TaskFileSubmodule { .. }))?;
    let mut sibling = task_view("./vendor/subway/lint.ts", &[])?;
    sibling.gitlinks.insert(path("vendor/sub")?);
    fault_is(&sibling, |f| matches!(f, LintFault::TaskMissing(_)))
}
