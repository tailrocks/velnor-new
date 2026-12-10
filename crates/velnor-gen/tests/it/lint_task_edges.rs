// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::GenerateError;
use velnor_model::RepoView;
use velnor_rust::{DetectError, LintFault, Reason};

use crate::facts::{TestResult, path};
use crate::lint_checks::{fault_is, refusal, task_view, with_mise};
use crate::pipeline::{pin_helper, workflow};

const LINT_EDGE: &str = "[[lint]]\nkind = 'mise-task'\ntask = 'edge'\n";

fn edge_view(definition: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    with_mise(LINT_EDGE, &format!("\n[tasks.edge]\n{definition}"))
}

fn with_gen(definition: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    with_mise(
        LINT_EDGE,
        &format!("\n[tasks.edge]\n{definition}\n[tasks.gen]\nrun = \"true\"\n"),
    )
}

fn executable(view: &mut RepoView, file: &str) -> TestResult {
    view.tracked_paths.insert(path(file)?);
    view.executables.insert(path(file)?);
    Ok(())
}

#[test]
fn a_lint_task_that_runs_a_file_is_refused() -> TestResult {
    let view = edge_view("file = \"scripts/link.sh\"\n")?;
    fault_is(&view, |f| {
        matches!(
            f,
            LintFault::TaskEdge {
                key: "file",
                target: None,
                ..
            }
        )
    })
}

#[test]
fn a_dependency_that_no_task_table_defines_is_refused() -> TestResult {
    for (key, body) in [
        ("depends", "run = \"true\"\ndepends = [\"gen\"]\n"),
        (
            "depends",
            "run = \"true\"\ndepends = [{ task = \"gen\" }]\n",
        ),
        ("depends_post", "run = \"true\"\ndepends_post = [\"gen\"]\n"),
        ("run", "run = { task = \"gen\" }\n"),
        ("run", "run = [{ task = \"gen\" }]\n"),
        ("run", "run = [\"true\", { tasks = [\"gen\"] }]\n"),
    ] {
        fault_is(&edge_view(body)?, |f| {
            matches!(f, LintFault::TaskEdge { key: found, target: Some(target), .. }
                if *found == key && target == "gen")
        })
        .map_err(|error| format!("{body}: {error}"))?;
    }
    Ok(())
}

#[test]
fn a_dependency_that_a_task_folder_file_also_provides_is_defined_twice() -> TestResult {
    let mut view = with_gen("run = \"true\"\ndepends = [\"gen\"]\n")?;
    workflow(&view)?;
    executable(&mut view, "mise-tasks/gen")?;
    fault_is(
        &view,
        |f| matches!(f, LintFault::TaskDefinedTwice { task, .. } if task == "gen"),
    )
}

#[test]
fn a_pattern_or_a_tag_in_a_dependency_is_refused() -> TestResult {
    for (key, body, target) in [
        (
            "depends",
            "run = \"true\"\ndepends = [\"gen:*\"]\n",
            "gen:*",
        ),
        (
            "depends",
            "run = \"true\"\ndepends = [\"gen:**\"]\n",
            "gen:**",
        ),
        ("depends", "run = \"true\"\ndepends = [\"a*b*\"]\n", "a*b*"),
        ("depends", "run = \"true\"\ndepends = [\"gen?\"]\n", "gen?"),
        (
            "depends",
            "run = \"true\"\ndepends = [\"g[ab]\"]\n",
            "g[ab]",
        ),
        (
            "depends",
            "run = \"true\"\ndepends = [\"{a,b}\"]\n",
            "{a,b}",
        ),
        (
            "depends_post",
            "run = \"true\"\ndepends_post = [\"gen*\"]\n",
            "gen*",
        ),
        ("run", "run = { task = \"gen*\" }\n", "gen*"),
        (
            "depends",
            "run = \"true\"\ndepends = [{ tag = \"lint\" }]\n",
            "{ tag }",
        ),
        (
            "depends_post",
            "run = \"true\"\ndepends_post = { tag = \"lint\" }\n",
            "{ tag }",
        ),
    ] {
        fault_is(&with_gen(body)?, |f| {
            matches!(f, LintFault::TaskPattern { key: found, target: found_target, .. }
                if *found == key && found_target == target)
        })
        .map_err(|error| format!("{body}: {error}"))?;
    }
    Ok(())
}

#[test]
fn a_lint_task_may_depend_on_declared_tasks_and_cycles_end() -> TestResult {
    for body in [
        "run = \"true\"\ndepends = [\"gen\"]\n",
        "run = \"true\"\ndepends = \"gen --flag\"\n",
        "run = \"true\"\ndepends_post = [\"gen\"]\n",
        "run = { task = \"gen\" }\n",
        "run = [\"true\", { tasks = [\"gen\"] }]\n",
        "run = \"true\"\nwait_for = [\"unknown\"]\n",
    ] {
        let mut view = edge_view(body)?;
        let file = path("mise.toml")?;
        let mut text = String::from_utf8(view.files[&file].clone())?;
        text.push_str("\n[tasks.gen]\nrun = \"true\"\ndepends = [\"edge\"]\n");
        view.files.insert(file, text.into_bytes());
        workflow(&view).map_err(|error| format!("{body}: {error}"))?;
    }
    Ok(())
}

#[test]
fn a_self_contained_lint_task_is_still_accepted() -> TestResult {
    for body in ["run = \"true\"\n", "run = [\"true\", \"echo done\"]\n"] {
        workflow(&edge_view(body)?)?;
    }
    Ok(())
}

#[test]
fn an_edge_in_any_config_file_refuses_the_task_whichever_config_defines_it_last() -> TestResult {
    let plain = "[tasks.edge]\nrun = \"true\"\n";
    let edged = "[tasks.edge]\nrun = \"true\"\ndepends = [\"gen\"]\n";
    for (first, second) in [(edged, plain), (plain, edged)] {
        let mut view = with_mise(LINT_EDGE, &format!("\n{first}"))?;
        view.files
            .insert(path(".mise.toml")?, second.as_bytes().to_vec());
        fault_is(&view, |f| {
            matches!(f, LintFault::TaskEdge { key: "depends", .. })
        })?;
    }
    Ok(())
}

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
fn a_symlink_or_gitlink_below_a_task_folder_matters_only_to_the_tasks_it_could_provide()
-> TestResult {
    for (link, task) in [
        ("mise-tasks/dir", "dir:x"),
        ("mise-tasks/sub/inner", "sub:inner:x"),
        (".mise/tasks/dir", "dir:deep:x"),
        (".config/mise/tasks/x", "x:y"),
    ] {
        let mut symlink = task_view(task, &[])?;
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
        let mut gitlink = task_view(task, &[])?;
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
    let declared = "\n[tasks.\"directory:x\"]\nrun = \"true\"\n";
    for (link, task) in [
        ("mise-tasks/dir", "check"),
        ("mise-tasks/dir", "directory:x"),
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
fn a_link_that_could_provide_a_dependency_refuses_the_lint() -> TestResult {
    let body = "run = \"true\"\ndepends = [\"dir:x\"]\n\n[tasks.\"dir:x\"]\nrun = \"true\"\n";
    let mut view = edge_view(body)?;
    workflow(&view)?;
    view.tracked_paths.insert(path("mise-tasks/dir")?);
    view.symlinks.insert(path("mise-tasks/dir")?);
    fault_is(
        &view,
        |f| matches!(f, LintFault::TaskFolderLink { task, kind: "symlink", .. } if task == "dir:x"),
    )?;
    view.symlinks.clear();
    view.gitlinks.insert(path("mise-tasks/dir")?);
    fault_is(
        &view,
        |f| matches!(f, LintFault::TaskFolderLink { task, kind: "submodule", .. } if task == "dir:x"),
    )
}

#[test]
fn a_colon_in_a_task_folder_entry_name_matters_only_beside_a_link_that_could_shadow_it()
-> TestResult {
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
fn task_config_in_a_mise_config_is_refused_so_no_extra_task_folder_is_read() -> TestResult {
    let config = "[[lint]]\nkind = 'mise-task'\ntask = 'check'\n";
    for extra in [
        "\n[task_config]\nincludes = [\"more-tasks\"]\n",
        "\n[task_config]\ndir = \"x\"\n",
    ] {
        let error = refusal(&with_mise(config, extra)?)?;
        assert!(
            matches!(
                error,
                GenerateError::Detect(DetectError::Invalid {
                    reason: Reason::MiseOverridesFlags(ref key),
                    ..
                }) if key == "task_config"
            ),
            "{error:?}"
        );
    }
    Ok(())
}

#[test]
fn a_file_task_needs_a_helper_that_reads_it_as_a_lint_input() -> TestResult {
    for (version, accepted) in [("0.1.129", false), ("0.1.130", true), ("0.1.131", true)] {
        let mut view = task_view("./scripts/lint.ts", &[("scripts/lint.ts", true)])?;
        pin_helper(&mut view, version)?;
        if accepted {
            workflow(&view).map_err(|error| format!("{version}: {error}"))?;
        } else {
            assert!(
                matches!(refusal(&view)?, GenerateError::FileTaskHelperTooOld(_)),
                "{version}"
            );
        }
    }
    let mut named = task_view("check", &[])?;
    pin_helper(&mut named, "0.1.129")?;
    workflow(&named)?;
    Ok(())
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
