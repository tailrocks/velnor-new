// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use crate::io::Repo;
use crate::io_plan::{plan_repo, stale_plan_command};

const TASK: &str = "./scripts/lint.ts";
const FILE_TASK_HELPER: &str = "0.1.130";
const MISE: &str = include_str!("../../../../generator/samples/helper-lock/view/mise.toml");
const MISE_LOCK: &str = include_str!("../../../../generator/samples/helper-lock/view/mise.lock");
const HELPER_LOCK: &str =
    include_str!("../../../../generator/samples/helper-lock/view/.velnor/rust-ci.lock");

fn config(task: &str) -> String {
    format!("[[lint]]\nkind = 'mise-task'\nid = 'file'\ntask = '{task}'\n")
}

fn chmod_index(repo: &Repo, path: &str, executable: bool) {
    repo.git(&[
        "update-index",
        if executable {
            "--chmod=+x"
        } else {
            "--chmod=-x"
        },
        path,
    ]);
}

fn chmod_disk(repo: &Repo, path: &str, executable: bool) {
    let mode = if executable { 0o755 } else { 0o644 };
    fs::set_permissions(repo.root().join(path), Permissions::from_mode(mode))
        .unwrap_or_else(|e| unreachable!("{e}"));
}

fn file_repo(name: &str) -> Repo {
    let repo = plan_repo(name);
    repo.git(&["config", "core.fileMode", "false"]);
    repo.write_all(&[
        (
            ".velnor/rust-ci.lock",
            &HELPER_LOCK.replace("0.1.81", FILE_TASK_HELPER),
        ),
        ("mise.toml", MISE),
        ("mise.lock", MISE_LOCK),
        (".velnor/rust-ci.toml", &config(TASK)),
        ("scripts/lint.ts", "x\n"),
    ]);
    chmod_index(&repo, "scripts/lint.ts", true);
    chmod_disk(&repo, "scripts/lint.ts", true);
    velnor_gen::io::write_metadata(repo.root()).unwrap_or_else(|e| unreachable!("{e}"));
    repo
}

struct Verdicts {
    generate: Result<(), String>,
    plan: bool,
    save: bool,
}

fn verdicts(repo: &Repo) -> Verdicts {
    let generate = velnor_gen::io::read_checkout(repo.root())
        .map_err(|e| e.to_string())
        .and_then(|checkout| {
            velnor_gen::generated_files(&checkout.view)
                .map(drop)
                .map_err(|e| e.to_string())
        });
    let outputs = repo.root().join("outputs");
    fs::write(&outputs, "").unwrap_or_else(|e| unreachable!("{e}"));
    let plan = stale_plan_command(repo)
        .arg("plan")
        .env("GITHUB_OUTPUT", &outputs)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .status
        .success();
    let save = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["inputs", "save", "--target-dir", "target"])
        .env_remove("CARGO_TARGET_DIR")
        .current_dir(repo.root())
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .status
        .success();
    Verdicts {
        generate,
        plan,
        save,
    }
}

fn accepted(repo: &Repo) {
    let found = verdicts(repo);
    assert_eq!(found.generate, Ok(()), "generate must accept");
    assert!(found.plan, "plan must accept");
    assert!(found.save, "inputs save must accept");
}

fn refused(repo: &Repo, fault: &str) {
    let found = verdicts(repo);
    let error = found.generate.err().unwrap_or_default();
    assert!(
        error.contains("lint runs the mise task") && error.contains(fault),
        "generate must refuse with {fault:?}: {error:?}"
    );
    assert!(!found.plan, "plan must refuse");
    assert!(!found.save, "inputs save must refuse");
}

#[test]
fn an_index_executable_file_is_accepted_by_every_reader_although_the_work_tree_mode_differs() {
    let repo = file_repo("lint-index-exec");
    chmod_disk(&repo, "scripts/lint.ts", false);
    accepted(&repo);
}

#[test]
fn an_index_non_executable_file_is_refused_by_every_reader_although_the_work_tree_mode_differs() {
    let repo = file_repo("lint-index-plain");
    chmod_index(&repo, "scripts/lint.ts", false);
    refused(&repo, "not executable");
}

#[test]
fn a_task_file_inside_a_submodule_is_refused_by_every_reader() {
    let inner = Repo::new("lint-inner");
    inner.write("scripts/lint.ts", "x\n");
    chmod_index(&inner, "scripts/lint.ts", true);
    inner.commit();
    let repo = file_repo("lint-outer");
    repo.git(&[
        "-c",
        "protocol.file.allow=always",
        "submodule",
        "add",
        "--quiet",
        &inner.root().display().to_string(),
        "vendor/sub",
    ]);
    repo.write(
        ".velnor/rust-ci.toml",
        &config("./vendor/sub/scripts/lint.ts"),
    );
    refused(&repo, "submodule");
}

#[test]
fn a_task_file_with_a_filter_attribute_is_refused_by_every_reader() {
    for (name, attributes_path, rule) in [
        (
            "lint-filter-lfs",
            ".gitattributes",
            "scripts/lint.ts filter=lfs diff=lfs merge=lfs -text\n",
        ),
        ("lint-filter-glob", ".gitattributes", "*.ts filter=demo\n"),
        (
            "lint-filter-nested",
            "scripts/.gitattributes",
            "lint.ts filter=demo\n",
        ),
    ] {
        let repo = file_repo(name);
        accepted(&repo);
        repo.write(attributes_path, rule);
        fs::remove_file(repo.root().join(attributes_path)).unwrap_or_else(|e| unreachable!("{e}"));
        refused(&repo, "filter");
    }
}

#[test]
fn a_tracked_symlink_below_a_task_folder_refuses_every_task_that_is_not_a_file_path() {
    let repo = file_repo("lint-folder-link");
    accepted(&repo);
    fs::create_dir_all(repo.root().join("mise-tasks")).unwrap_or_else(|e| unreachable!("{e}"));
    std::os::unix::fs::symlink("../scripts", repo.root().join("mise-tasks/dir"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    repo.git(&["add", "--all"]);
    accepted(&repo);
    for task in ["dir:x", "lint"] {
        repo.write(".velnor/rust-ci.toml", &config(task));
        repo.write(
            "mise.toml",
            &format!("{MISE}\n[tasks.\"{task}\"]\nrun = \"true\"\n"),
        );
        refused(&repo, "symlink");
    }
}

#[test]
fn a_colon_in_a_task_folder_file_name_does_not_refuse_an_unrelated_task() {
    let repo = file_repo("lint-folder-colon");
    accepted(&repo);
    repo.write("mise-tasks/dir:x", "x\n");
    chmod_index(&repo, "mise-tasks/dir:x", true);
    accepted(&repo);
}

fn linked(repo: &Repo, link: &str, target: &str) {
    let at = repo.root().join(link);
    fs::create_dir_all(at.parent().unwrap_or_else(|| unreachable!("{link}")))
        .unwrap_or_else(|e| unreachable!("{e}"));
    std::os::unix::fs::symlink(target, at).unwrap_or_else(|e| unreachable!("{e}"));
}

fn mise_task_repo(name: &str, task: &str) -> Repo {
    let repo = file_repo(name);
    repo.write(".velnor/rust-ci.toml", &config("lint"));
    repo.write("mise.toml", &format!("{MISE}\n[tasks.lint]\n{task}\n"));
    repo.write("scripts/real.sh", "#!/bin/sh\n");
    chmod_index(&repo, "scripts/real.sh", true);
    repo
}

#[test]
fn the_mise_layouts_that_follow_a_name_out_of_the_checked_file_are_refused_by_every_reader() {
    for (name, task, link, target, fault) in [
        (
            "lint-edge-file",
            "file = \"scripts/link.sh\"",
            "scripts/link.sh",
            "real.sh",
            "uses file",
        ),
        (
            "lint-edge-depends-link",
            "run = \"true\"\ndepends = [\"gen\"]",
            "mise-tasks/gen",
            "../scripts/real.sh",
            "mise-tasks/gen is a symlink on a mise task folder path",
        ),
    ] {
        let repo = mise_task_repo(name, task);
        linked(&repo, link, target);
        repo.git(&["add", "--all"]);
        refused(&repo, fault);
    }
}

#[test]
fn a_mise_header_in_the_lint_file_is_refused_by_every_reader() {
    let repo = file_repo("lint-header");
    accepted(&repo);
    repo.write("scripts/lint.ts", "#!/bin/sh\n#MISE depends=[\"gen\"]\n");
    repo.git(&["add", "--all"]);
    refused(&repo, "sets depends in a MISE header");
}

#[test]
fn a_lint_file_left_out_of_a_sparse_work_tree_is_read_from_its_index_blob() {
    let repo = file_repo("lint-file-sparse");
    accepted(&repo);
    fs::remove_file(repo.root().join("scripts/lint.ts")).unwrap_or_else(|e| unreachable!("{e}"));
    accepted(&repo);
}

#[test]
fn a_mise_header_in_the_index_blob_is_refused_although_the_work_tree_lacks_the_file() {
    let repo = file_repo("lint-header-blob");
    repo.write("scripts/lint.ts", "#!/bin/sh\n#MISE depends=[\"gen\"]\n");
    repo.git(&["add", "scripts/lint.ts"]);
    fs::remove_file(repo.root().join("scripts/lint.ts")).unwrap_or_else(|e| unreachable!("{e}"));
    refused(&repo, "sets depends in a MISE header");
}

#[test]
fn a_dependency_that_no_task_defines_is_refused_by_every_reader() {
    let repo = mise_task_repo(
        "lint-edge-depends-undefined",
        "run = \"true\"\ndepends = [\"gen\"]",
    );
    repo.git(&["add", "--all"]);
    refused(&repo, "reaches gen through depends");
}

#[test]
fn a_symlinked_task_directory_that_shadows_a_colon_name_is_refused_by_every_reader() {
    let repo = file_repo("lint-colon-shadow");
    repo.write(".velnor/rust-ci.toml", &config("dir:x"));
    repo.write("mise-tasks/dir:x", "#!/bin/sh\n");
    chmod_index(&repo, "mise-tasks/dir:x", true);
    repo.write("dirsrc/x", "#!/bin/sh\n");
    chmod_index(&repo, "dirsrc/x", true);
    linked(&repo, "mise-tasks/dir", "../dirsrc");
    repo.git(&["add", "--all"]);
    refused(&repo, "symlink");
}
