// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use crate::io::Repo;
use crate::io_plan::{plan_repo, stale_plan_command};

const TASK: &str = "./scripts/lint.ts";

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
        (".velnor/rust-ci.toml", &config(TASK)),
        ("scripts/lint.ts", "x\n"),
    ]);
    chmod_index(&repo, "scripts/lint.ts", true);
    chmod_disk(&repo, "scripts/lint.ts", true);
    velnor_gen::io::write_metadata(repo.root()).unwrap_or_else(|e| unreachable!("{e}"));
    repo
}

struct Verdicts {
    generate: bool,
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
        })
        .map_or_else(
            |error| !error.contains("lint runs the mise task"),
            |()| true,
        );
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

fn assert_all(repo: &Repo, accepted: bool) {
    let found = verdicts(repo);
    assert_eq!(
        (found.generate, found.plan, found.save),
        (accepted, accepted, accepted),
        "generate, plan and inputs save must give one answer"
    );
}

#[test]
fn an_index_executable_file_is_accepted_by_every_reader_although_the_work_tree_mode_differs() {
    let repo = file_repo("lint-index-exec");
    chmod_disk(&repo, "scripts/lint.ts", false);
    assert_all(&repo, true);
}

#[test]
fn an_index_non_executable_file_is_refused_by_every_reader_although_the_work_tree_mode_differs() {
    let repo = file_repo("lint-index-plain");
    chmod_index(&repo, "scripts/lint.ts", false);
    assert_all(&repo, false);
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
    assert_all(&repo, false);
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
        assert_all(&repo, true);
        repo.write(attributes_path, rule);
        fs::remove_file(repo.root().join(attributes_path)).unwrap_or_else(|e| unreachable!("{e}"));
        assert_all(&repo, false);
    }
}

#[test]
fn a_tracked_symlink_on_a_task_folder_path_is_refused_by_every_reader() {
    let repo = file_repo("lint-folder-link");
    assert_all(&repo, true);
    fs::create_dir_all(repo.root().join("mise-tasks")).unwrap_or_else(|e| unreachable!("{e}"));
    std::os::unix::fs::symlink("../scripts", repo.root().join("mise-tasks/dir"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    repo.git(&["add", "--all"]);
    assert_all(&repo, false);
}

#[test]
fn a_colon_in_a_task_folder_file_name_is_refused_by_every_reader() {
    let repo = file_repo("lint-folder-colon");
    assert_all(&repo, true);
    repo.write("mise-tasks/dir:x", "x\n");
    chmod_index(&repo, "mise-tasks/dir:x", true);
    assert_all(&repo, false);
}
