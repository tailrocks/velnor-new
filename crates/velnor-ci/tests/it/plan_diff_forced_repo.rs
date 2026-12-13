// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::json;

use crate::plan_diff::{plan, read};
use crate::plan_diff_repo::git;
use crate::support::fresh_dir;

pub(crate) struct Package {
    pub(crate) name: String,
    pub(crate) dir: String,
}

pub(crate) struct Planned {
    pub(crate) skipped: BTreeSet<String>,
    pub(crate) stderr: String,
}

impl Planned {
    pub(crate) fn skips(&self, package: &str) -> bool {
        self.skipped.contains(&format!("rust-{package}"))
    }
}

pub(crate) fn commit(repo: &Path, message: &str) -> String {
    git(
        repo,
        &[
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "-q",
            "--no-verify",
            "-m",
            message,
        ],
    );
    git(repo, &["rev-parse", "HEAD"])
}

pub(crate) fn request(packages: &[Package], base: &str, head: &str) -> String {
    let routes: Vec<_> = packages
        .iter()
        .map(|package| {
            json!({
                "job_id": format!("rust-{}", package.name),
                "logical_job_id": format!("rust-{}", package.name),
                "runner": "scale-set:velnor+ubuntu-26.04-scale-set",
                "target": "x86_64-unknown-linux-gnu",
                "task_ids": [format!("stack/rust/{}/build/default", package.dir)],
            })
        })
        .collect();
    json!({
        "base": base,
        "event": "pull_request",
        "head": head,
        "lane_inventory": {"mode": null, "routes": routes},
        "named_check_lanes": {},
        "op": "plan-v1",
        "repository": "tailrocks/velnor-new",
        "root": ".",
        "schema": 1,
    })
    .to_string()
}

pub(crate) fn planned(repo: &Path, request: &str) -> Planned {
    let io = fresh_dir("velnor-ci-forced", "io");
    let file = io.join("plan-request.json");
    fs::write(&file, request).unwrap_or_else(|e| unreachable!("{e}"));
    let outputs = io.join("outputs");
    let output = plan(repo, &file, &outputs);
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    assert!(output.status.success(), "{stderr}");
    let written = read(&outputs);
    let line = written
        .lines()
        .find_map(|line| line.strip_prefix("not_affected_jobs="))
        .unwrap_or_default();
    Planned {
        skipped: line
            .split(',')
            .filter(|token| !token.is_empty())
            .map(str::to_owned)
            .collect(),
        stderr,
    }
}

pub(crate) fn plan_change(repo: &Path, packages: &[Package], base: &str, changed: &str) -> Planned {
    git(repo, &["checkout", "-q", "-f", "--detach", base]);
    let path = repo.join(changed);
    let mut bytes = fs::read(&path).unwrap_or_else(|e| unreachable!("{changed}: {e}"));
    bytes.push(b'\n');
    fs::write(&path, bytes).unwrap_or_else(|e| unreachable!("{e}"));
    git(repo, &["add", changed]);
    let head = commit(repo, "change");
    let result = planned(repo, &request(packages, base, &head));
    git(repo, &["checkout", "-q", "-f", "--detach", base]);
    result
}

pub(crate) fn repository_root() -> PathBuf {
    let output = Command::new("git")
        .arg("-C")
        .arg(env!("CARGO_MANIFEST_DIR"))
        .args(["rev-parse", "--show-toplevel"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success());
    PathBuf::from(String::from_utf8_lossy(&output.stdout).trim())
}

fn tracked_entries(root: &Path) -> Vec<(String, String)> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-s", "-z"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success());
    output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|record| !record.is_empty())
        .filter_map(|record| {
            let text = String::from_utf8_lossy(record);
            let (meta, path) = text.split_once('\t')?;
            Some((meta.split(' ').next()?.to_owned(), path.to_owned()))
        })
        .collect()
}

fn copy_entry(root: &Path, repo: &Path, path: &str) {
    let from = root.join(path);
    let Ok(meta) = fs::symlink_metadata(&from) else {
        return;
    };
    let to = repo.join(path);
    fs::create_dir_all(to.parent().unwrap_or(repo)).unwrap_or_else(|e| unreachable!("{e}"));
    if meta.file_type().is_symlink() {
        let target = fs::read_link(&from).unwrap_or_else(|e| unreachable!("{e}"));
        std::os::unix::fs::symlink(target, &to).unwrap_or_else(|e| unreachable!("{e}"));
    } else {
        fs::copy(&from, &to).unwrap_or_else(|e| unreachable!("{path}: {e}"));
    }
}

pub(crate) struct RealTree {
    pub(crate) repo: velnor_test_support::ScratchDir,
    pub(crate) base: String,
    pub(crate) packages: Vec<Package>,
    pub(crate) tracked: BTreeSet<String>,
}

pub(crate) fn real_tree(name: &str) -> RealTree {
    let root = repository_root();
    let repo = fresh_dir("velnor-ci-forced", name);
    let files: Vec<String> = tracked_entries(&root)
        .into_iter()
        .filter(|(mode, path)| mode != "160000" && path != ".gitattributes")
        .map(|(_, path)| path)
        .collect();
    std::thread::scope(|scope| {
        for chunk in files.chunks(files.len() / 8 + 1) {
            let (root, repo) = (&root, &repo);
            scope.spawn(move || chunk.iter().for_each(|path| copy_entry(root, repo, path)));
        }
    });
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "-f", "-A"]);
    let base = commit(&repo, "base");
    let manifest = read(&repo.join("Cargo.toml"));
    let table: toml::Table = manifest.parse().unwrap_or_else(|e| unreachable!("{e}"));
    let packages = table["workspace"]["members"]
        .as_array()
        .unwrap_or_else(|| unreachable!("members"))
        .iter()
        .filter_map(toml::Value::as_str)
        .map(|dir| {
            let member: toml::Table = read(&repo.join(dir).join("Cargo.toml"))
                .parse()
                .unwrap_or_else(|e| unreachable!("{e}"));
            Package {
                name: member["package"]["name"]
                    .as_str()
                    .unwrap_or_else(|| unreachable!("name"))
                    .to_owned(),
                dir: dir.to_owned(),
            }
        })
        .collect();
    let tracked = git(&repo, &["ls-files"])
        .lines()
        .map(str::to_owned)
        .collect();
    RealTree {
        repo,
        base,
        packages,
        tracked,
    }
}

pub(crate) fn worktrees(tree: &RealTree, count: usize) -> Vec<velnor_test_support::ScratchDir> {
    (0..count)
        .map(|index| {
            let dir = fresh_dir("velnor-ci-forced", &format!("worker-{index}"));
            git(
                &tree.repo,
                &[
                    "worktree",
                    "add",
                    "-q",
                    "--detach",
                    &dir.to_string_lossy(),
                    &tree.base,
                ],
            );
            dir
        })
        .collect()
}
