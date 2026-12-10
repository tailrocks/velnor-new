// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::RepoView;

use crate::facts::{TestResult, path};
use crate::lint_checks::{refused, task_view, with_mise};
use crate::pipeline::{pin_helper, workflow};

fn edge_view(definition: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let config = "[[lint]]\nkind = 'mise-task'\ntask = 'edge'\n";
    with_mise(config, &format!("\n[tasks.edge]\n{definition}"))
}

#[test]
fn a_lint_task_that_runs_a_file_is_refused_and_the_message_names_the_fix() -> TestResult {
    let error = workflow(&edge_view("file = \"scripts/link.sh\"\n")?)
        .err()
        .ok_or("accepted")?
        .to_string();
    assert!(
        error.contains("uses file") && error.contains("own run"),
        "{error}"
    );
    Ok(())
}

#[test]
fn a_dependency_that_no_task_table_defines_is_refused_and_the_message_names_the_fix() -> TestResult
{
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
        let error = workflow(&edge_view(body)?)
            .err()
            .ok_or(format!("{body} accepted"))?
            .to_string();
        assert!(
            error.contains(&format!("reaches gen through {key}"))
                && error.contains("define gen in a [tasks] table"),
            "{body}: {error}"
        );
    }
    Ok(())
}

#[test]
fn a_dependency_that_a_task_folder_file_provides_is_refused_even_when_a_table_defines_it()
-> TestResult {
    let tasks =
        "[tasks.edge]\nrun = \"true\"\ndepends = [\"gen\"]\n\n[tasks.gen]\nrun = \"true\"\n";
    let config = "[[lint]]\nkind = 'mise-task'\ntask = 'edge'\n";
    let mut view = with_mise(config, &format!("\n{tasks}"))?;
    workflow(&view)?;
    view.tracked_paths.insert(path("mise-tasks/gen")?);
    view.executables.insert(path("mise-tasks/gen")?);
    refused(&view, "reaches gen through depends")?;
    let wild = "[tasks.edge]\nrun = \"true\"\ndepends = [\"gen:*\"]\n\n[tasks.\"gen:a\"]\nrun = \"true\"\n";
    let mut view = with_mise(config, &format!("\n{wild}"))?;
    workflow(&view)?;
    view.tracked_paths.insert(path("mise-tasks/gen/b")?);
    refused(&view, "reaches gen:* through depends")?;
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
        "run = \"true\"\ndepends = [\"gen*\"]\n",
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
        let mut view = with_mise(
            "[[lint]]\nkind = 'mise-task'\ntask = 'edge'\n",
            &format!("\n{first}"),
        )?;
        view.files
            .insert(path(".mise.toml")?, second.as_bytes().to_vec());
        refused(&view, "through depends")?;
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
        refused(&symlink, "symlink")?;
        let mut gitlink = task_view("check", &[])?;
        gitlink.tracked_paths.insert(path(link)?);
        gitlink.gitlinks.insert(path(link)?);
        refused(&gitlink, "submodule")?;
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
        refused(&symlink, "symlink")?;
        let mut gitlink = task_view(task, &[])?;
        gitlink.tracked_paths.insert(path(link)?);
        gitlink.gitlinks.insert(path(link)?);
        refused(&gitlink, "submodule")?;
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
        view.tracked_paths.insert(path("scripts/lint.ts")?);
        view.executables.insert(path("scripts/lint.ts")?);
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
    refused(&shadowed, "symlink")?;
    Ok(())
}

#[test]
fn a_task_folder_file_that_is_not_executable_is_still_accepted_and_does_not_clash_with_a_table()
-> TestResult {
    workflow(&task_view("lint", &[("mise-tasks/lint.ts", false)])?)?;
    workflow(&task_view("check", &[("mise-tasks/check", false)])?)?;
    refused(
        &task_view("check", &[("mise-tasks/check", true)])?,
        "defined twice",
    )?;
    Ok(())
}

#[test]
fn a_file_task_needs_a_helper_that_reads_it_as_a_lint_input() -> TestResult {
    let files = [("scripts/lint.ts", true)];
    for (version, accepted) in [("0.1.129", false), ("0.1.130", true), ("0.1.131", true)] {
        let mut view = task_view("./scripts/lint.ts", &files)?;
        pin_helper(&mut view, version)?;
        let outcome = workflow(&view);
        assert_eq!(outcome.is_ok(), accepted, "{version}: {:?}", outcome.err());
        if !accepted {
            let error = outcome.err().ok_or("accepted")?.to_string();
            assert!(
                error.contains("0.1.130") && error.contains("./<path>"),
                "{error}"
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
        refused(&view, "filter")?;
    }
    let mut unrelated = task_view("lint", &[("mise-tasks/lint.ts", true)])?;
    unrelated.filtered.insert(path("docs/model.bin")?);
    workflow(&unrelated)?;
    Ok(())
}

#[test]
fn a_lint_name_defined_in_a_mise_table_and_by_a_task_folder_file_is_refused_as_defined_twice()
-> TestResult {
    for (provider, executable) in [("mise-tasks/check", true), ("mise-tasks/check.ts", true)] {
        refused(
            &task_view("check", &[(provider, executable)])?,
            "defined twice",
        )?;
    }
    let mut linked = task_view("check", &[("mise-tasks/check.sh", true)])?;
    linked.symlinks.insert(path("mise-tasks/check.sh")?);
    refused(&linked, "symlink")?;
    workflow(&task_view("check", &[("scripts/check", true)])?)?;
    Ok(())
}

#[test]
fn an_explicit_task_path_below_a_gitlink_is_a_submodule_fault_although_the_index_does_not_list_it()
-> TestResult {
    let mut view = task_view("./vendor/sub/scripts/lint.ts", &[])?;
    view.gitlinks.insert(path("vendor/sub")?);
    view.tracked_paths.insert(path("vendor/sub")?);
    refused(&view, "submodule")?;
    let mut sibling = task_view("./vendor/subway/lint.ts", &[])?;
    sibling.gitlinks.insert(path("vendor/sub")?);
    refused(&sibling, "neither")?;
    Ok(())
}
