// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::RepoView;

use crate::facts::{TestResult, path};
use crate::lint_checks::{refused, task_view, with_mise};
use crate::pipeline::workflow;

const EDGES: [(&str, &str); 7] = [
    ("file", "file = \"scripts/link.sh\"\n"),
    ("depends", "run = \"true\"\ndepends = [\"gen\"]\n"),
    ("depends_post", "run = \"true\"\ndepends_post = [\"gen\"]\n"),
    ("wait_for", "run = \"true\"\nwait_for = [\"gen\"]\n"),
    ("run", "run = { task = \"gen\" }\n"),
    ("run", "run = [{ task = \"gen\" }]\n"),
    ("run", "run = [\"true\", { tasks = [\"gen\"] }]\n"),
];

fn edge_view(definition: &str) -> Result<RepoView, Box<dyn std::error::Error>> {
    let config = "[[lint]]\nkind = 'mise-task'\ntask = 'edge'\n";
    with_mise(config, &format!("\n[tasks.edge]\n{definition}"))
}

#[test]
fn a_lint_task_that_names_a_file_or_another_task_is_refused() -> TestResult {
    for (key, body) in EDGES {
        let error = workflow(&edge_view(body)?).err().ok_or(format!("{body} accepted"))?;
        assert!(error.to_string().contains(&format!("uses {key}")), "{body}: {error}");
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
        let mut view = with_mise("[[lint]]\nkind = 'mise-task'\ntask = 'edge'\n", &format!("\n{first}"))?;
        view.files.insert(path(".mise.toml")?, second.as_bytes().to_vec());
        refused(&view, "uses depends")?;
    }
    Ok(())
}

#[test]
fn a_tracked_symlink_or_gitlink_under_a_task_folder_is_refused_for_every_lint_task() -> TestResult {
    for link in [
        "mise-tasks/dir",
        "mise-tasks/sub/inner",
        ".mise-tasks/x",
        "mise/tasks/x",
        ".mise/tasks/x",
        ".config/mise/tasks/x",
        "mise-tasks",
        ".config/mise",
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
    let mut elsewhere = task_view("check", &[])?;
    for link in ["scripts/x", "mise-tasks-not/x", "docs/mise/tasks"] {
        elsewhere.tracked_paths.insert(path(link)?);
        elsewhere.symlinks.insert(path(link)?);
    }
    workflow(&elsewhere)?;
    Ok(())
}

#[test]
fn a_colon_in_a_task_folder_entry_name_is_refused() -> TestResult {
    for name in [
        "mise-tasks/dir:x",
        "mise-tasks/a:b/c",
        ".mise/tasks/x:y.sh",
        "mise-tasks/a/b:c",
    ] {
        let view = task_view("check", &[(name, true)])?;
        refused(&view, "colon")?;
    }
    workflow(&task_view("check", &[("mise-tasks/dir/x", true), ("scripts/a:b", true)])?)?;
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
fn a_lint_name_defined_in_a_mise_table_and_by_a_task_folder_file_is_refused_as_defined_twice() -> TestResult {
    for (provider, executable) in [
        ("mise-tasks/check", true),
        ("mise-tasks/check.ts", true),
        (".config/mise/tasks/check", false),
    ] {
        refused(&task_view("check", &[(provider, executable)])?, "defined twice")?;
    }
    let mut linked = task_view("check", &[("mise-tasks/check.sh", true)])?;
    linked.symlinks.insert(path("mise-tasks/check.sh")?);
    refused(&linked, "symlink")?;
    workflow(&task_view("check", &[("scripts/check", true)])?)?;
    Ok(())
}

#[test]
fn an_explicit_task_path_below_a_gitlink_is_a_submodule_fault_although_the_index_does_not_list_it() -> TestResult {
    let mut view = task_view("./vendor/sub/scripts/lint.ts", &[])?;
    view.gitlinks.insert(path("vendor/sub")?);
    view.tracked_paths.insert(path("vendor/sub")?);
    refused(&view, "submodule")?;
    let mut sibling = task_view("./vendor/subway/lint.ts", &[])?;
    sibling.gitlinks.insert(path("vendor/sub")?);
    refused(&sibling, "neither")?;
    Ok(())
}
