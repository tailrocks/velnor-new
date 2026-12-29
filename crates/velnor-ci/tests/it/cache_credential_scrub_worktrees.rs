// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::cache_private_repo::{GIT_LOCK, decide_with, private_checkout};
use crate::io::Repo;

pub(crate) const SECRET: &str = concat!("ghs_", "0123456789abcdefghijklmnopqrstuvwxyzAB");
pub(crate) const SAVED: &str = "save=true\nsources=true\n";
pub(crate) const REFUSED: &str = "save=true\nsources=false\n";

pub(crate) struct Home {
    pub(crate) repo: Repo,
}

impl Home {
    pub(crate) fn new(label: &str) -> Self {
        Self {
            repo: private_checkout(&format!("decide-worktrees-{label}"), GIT_LOCK),
        }
    }

    pub(crate) fn at(&self, relative: &str) -> PathBuf {
        self.repo.root().join("home").join(relative)
    }

    pub(crate) fn decide(&self, label: &str) -> (String, String) {
        let (output, written) = decide_with(&self.repo, Some("true"));
        assert!(output.status.success(), "{label}: {output:?}");
        (
            written,
            String::from_utf8_lossy(&output.stdout).into_owned(),
        )
    }

    pub(crate) fn refused_as_git_link(&self, label: &str) -> bool {
        let (written, stdout) = self.decide(label);
        written == REFUSED && stdout.contains("unchecked git link")
    }
}

fn git(directory: &Path, args: &[&str]) -> Output {
    let output = Command::new("git")
        .arg("-C")
        .arg(directory)
        .args(["-c", "user.name=lab", "-c", "user.email=lab@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
            "-c",
            "worktree.useRelativePaths=false",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "git {args:?}: {output:?}");
    output
}

fn text(path: &Path) -> &str {
    path.to_str().unwrap_or_else(|| unreachable!())
}

fn repository(home: &Home, path: &Path, bare: bool) {
    let seed = home.repo.root().join(format!(
        "seed-{}",
        path.file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    ));
    fs::create_dir_all(&seed).unwrap_or_else(|e| unreachable!("{e}"));
    git(&seed, &["init", "--quiet"]);
    git(
        &seed,
        &["commit", "--quiet", "--allow-empty", "--message", "first"],
    );
    let parent = path.parent().unwrap_or_else(|| unreachable!());
    fs::create_dir_all(parent).unwrap_or_else(|e| unreachable!("{e}"));
    let mut clone = vec!["clone", "--quiet"];
    if bare {
        clone.push("--bare");
    }
    clone.extend([text(&seed), text(path)]);
    git(parent, &clone);
    git(path, &["remote", "remove", "origin"]);
}

fn linked(main: &Path, worktree: &Path) -> PathBuf {
    git(
        main,
        &["worktree", "add", "--quiet", "-b", "topic", text(worktree)],
    );
    git(
        worktree,
        &["commit", "--quiet", "--allow-empty", "--message", "second"],
    );
    let message =
        format!("pull https://x-access-token:{SECRET}@github.com/acme/shared-lib: Fast-forward");
    git(worktree, &["update-ref", "-m", &message, "HEAD", "HEAD~1"]);
    let admin = git(worktree, &["rev-parse", "--absolute-git-dir"]).stdout;
    PathBuf::from(String::from_utf8_lossy(&admin).trim())
}

#[test]
fn a_linked_worktree_whose_reflog_holds_a_token_stops_the_sources_save() {
    let mut wrong = Vec::new();
    for (label, main, bare) in [
        ("bare-database", ".cargo/git/db/shared-1", true),
        ("database-checkout", ".cargo/git/db/shared-2/main", false),
        ("index", ".cargo/registry/index/index.example-1/main", false),
        ("cache", ".cargo/registry/cache/index.example-1/main", false),
    ] {
        let home = Home::new(label);
        let main = home.at(main);
        repository(&home, &main, bare);
        let worktree = main.with_file_name("topic");
        let admin = linked(&main, &worktree);
        assert!(admin.join("logs/HEAD").is_file(), "{label}");
        if !home.refused_as_git_link(label) {
            wrong.push(label);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
}

#[test]
fn a_worktree_whose_main_repository_lies_outside_the_saved_paths_is_refused_and_not_followed() {
    let mut wrong = Vec::new();
    for (label, worktree) in [
        ("database", ".cargo/git/db/topic"),
        ("cache", ".cargo/registry/cache/index.example-1/topic"),
    ] {
        let home = Home::new(&format!("outside-{label}"));
        let main = home.repo.root().join("outside").join("main");
        repository(&home, &main, false);
        let admin = linked(&main, &home.at(worktree));
        fs::create_dir_all(main.join(".git/hooks")).unwrap_or_else(|e| unreachable!("{e}"));
        fs::write(main.join(".git/hooks/post-checkout"), "exit 0\n")
            .unwrap_or_else(|e| unreachable!("{e}"));
        if !home.refused_as_git_link(label)
            || !admin.join("logs/HEAD").is_file()
            || !main.join(".git/logs/HEAD").is_file()
            || !main.join(".git/hooks/post-checkout").is_file()
        {
            wrong.push(label);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
}

#[test]
fn a_worktree_admin_without_link_files_keeps_outside_reflogs_out_of_the_save() {
    let mut wrong = Vec::new();
    for (label, main_path, bare) in [
        ("bare-database", ".cargo/git/db/shared-1", true),
        ("database-checkout", ".cargo/git/db/shared-2/main", false),
    ] {
        let home = Home::new(&format!("admin-without-links-{label}"));
        let main = home.at(main_path);
        repository(&home, &main, bare);
        let outside = home.repo.root().join("outside");
        fs::create_dir_all(&outside).unwrap_or_else(|e| unreachable!("{e}"));
        let worktree = outside.join(format!("worktree-{label}"));
        let admin = linked(&main, &worktree);
        assert!(admin.join("logs/HEAD").is_file(), "{label}");
        fs::remove_file(admin.join("commondir")).unwrap_or_else(|e| unreachable!("{e}"));
        fs::remove_file(admin.join("gitdir")).unwrap_or_else(|e| unreachable!("{e}"));
        let (written, stdout) = home.decide(label);
        if written != SAVED
            || admin.join("logs").exists()
            || !worktree.join(".git").exists()
            || !stdout.contains("saving")
        {
            wrong.push(label);
        }
    }
    assert_eq!(wrong, Vec::<&str>::new());
}
