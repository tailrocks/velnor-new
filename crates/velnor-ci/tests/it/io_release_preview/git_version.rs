// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use serde_json::json;

use super::server::run_ci;
use crate::io::Repo;
use crate::support::fresh_dir;

fn git_head(repo: &Repo) -> String {
    let out = Command::new("/usr/bin/git")
        .arg("-C")
        .arg(repo.root())
        .args(["rev-parse", "--verify", "HEAD"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(out.status.success());
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn three_commit_repo(name: &str) -> (Repo, String, String) {
    let repo = Repo::new(name);
    repo.write("a.txt", "1\n");
    repo.commit();
    let first = git_head(&repo);
    repo.write("a.txt", "2\n");
    repo.commit();
    repo.write("a.txt", "3\n");
    repo.commit();
    let head = git_head(&repo);
    (repo, first, head)
}

fn write_metadata(
    dir: &std::path::Path,
    file: &str,
    packages: &[(&str, &str)],
) -> std::path::PathBuf {
    let list: Vec<_> = packages
        .iter()
        .map(|(name, version)| json!({"name": name, "version": version}))
        .collect();
    let path = dir.join(file);
    fs::write(&path, json!({"packages": list}).to_string()).unwrap_or_else(|e| unreachable!("{e}"));
    path
}

#[test]
fn preview_version_counts_commits_and_writes_github_output() {
    let (repo, _, head) = three_commit_repo("pv-ok");
    repo.git(&["config", "core.fsmonitor", "exit 1"]);
    let meta = write_metadata(repo.root(), "meta.json", &[("widget", "0.7.0")]);
    let meta_arg = meta.to_str().unwrap_or_else(|| unreachable!());
    let run = run_ci(
        repo.root(),
        "/usr/bin:/bin",
        &[
            ("GIT_DIR", "/nonexistent"),
            ("GIT_CONFIG_GLOBAL", "/nonexistent/gitconfig"),
            ("GIT_CONFIG_PARAMETERS", "'core.fsmonitor=exit 1'"),
        ],
        &[
            "release",
            "preview-version",
            "--commit",
            &head,
            "--package",
            "widget",
            meta_arg,
        ],
    );
    assert!(run.success, "stderr={}", run.stderr);
    let expected = format!("version=0.7.0-preview.3+{}\n", &head[..7]);
    assert_eq!(run.stdout, expected);
    assert_eq!(run.github_output, expected);
}

#[test]
fn preview_version_refuses_shallow_clone() {
    let (src, _, head) = three_commit_repo("pv-src");
    let clone_dir = fresh_dir("velnor-ci-preview-shallow", "dst");
    let src_url = format!("file://{}", src.root().display());
    let status = Command::new("/usr/bin/git")
        .args(["clone", "--quiet", "--depth", "1", &src_url])
        .arg(clone_dir.path())
        .status()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(status.success());
    let meta = write_metadata(clone_dir.path(), "meta.json", &[("widget", "0.7.0")]);
    let meta_arg = meta.to_str().unwrap_or_else(|| unreachable!());
    let run = run_ci(
        clone_dir.path(),
        "/usr/bin:/bin",
        &[],
        &[
            "release",
            "preview-version",
            "--commit",
            &head,
            "--package",
            "widget",
            meta_arg,
        ],
    );
    assert!(!run.success);
    assert!(run.stderr.contains("shallow"), "stderr={}", run.stderr);
    assert_eq!(run.github_output, "");
}

#[test]
fn preview_version_refuses_head_mismatch() {
    let (repo, first, _) = three_commit_repo("pv-mismatch");
    let meta = write_metadata(repo.root(), "meta.json", &[("widget", "0.7.0")]);
    let meta_arg = meta.to_str().unwrap_or_else(|| unreachable!());
    let run = run_ci(
        repo.root(),
        "/usr/bin:/bin",
        &[],
        &[
            "release",
            "preview-version",
            "--commit",
            &first,
            "--package",
            "widget",
            meta_arg,
        ],
    );
    assert!(!run.success);
    assert!(run.stderr.contains("HEAD is"), "stderr={}", run.stderr);
    assert_eq!(run.github_output, "");
}

#[test]
fn preview_version_refuses_prerelease_and_mismatched_package_versions() {
    let (repo, _, head) = three_commit_repo("pv-bad-ver");
    let pre_meta = write_metadata(repo.root(), "pre.json", &[("widget", "0.7.0-rc.1")]);
    let pre_run = run_ci(
        repo.root(),
        "/usr/bin:/bin",
        &[],
        &[
            "release",
            "preview-version",
            "--commit",
            &head,
            "--package",
            "widget",
            pre_meta.to_str().unwrap_or_else(|| unreachable!()),
        ],
    );
    assert!(!pre_run.success);
    assert_eq!(pre_run.github_output, "");

    let mixed_meta = write_metadata(
        repo.root(),
        "mixed.json",
        &[("widget", "0.7.0"), ("widget-cli", "0.8.0")],
    );
    let mixed_run = run_ci(
        repo.root(),
        "/usr/bin:/bin",
        &[],
        &[
            "release",
            "preview-version",
            "--commit",
            &head,
            "--package",
            "widget",
            "--package",
            "widget-cli",
            mixed_meta.to_str().unwrap_or_else(|| unreachable!()),
        ],
    );
    assert!(!mixed_run.success);
    assert_eq!(mixed_run.github_output, "");
}
