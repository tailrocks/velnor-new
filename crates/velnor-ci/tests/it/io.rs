// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, File, FileTimes, Permissions};
use std::io::Cursor;
use std::os::unix::fs::{FileTypeExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::AtomicU64;
use std::time::SystemTime;

use velnor_ci::io::read_limited;

pub(crate) mod api;
mod helper;
mod serve;

pub(crate) use helper::{read_repo_file, run_helper_with_outputs, run_public_sources};
pub(crate) use serve::{hang_up, serve, serve_recording, serve_tls, serve_with_status};

use crate::support::{DEAD_PID, assert_dead, fresh_dir, fresh_dir_in};

#[test]
fn a_body_at_the_limit_is_read_whole() {
    let body =
        read_limited(Cursor::new(vec![7_u8; 16]), 16).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(body.len(), 16);
}

#[test]
fn a_body_over_the_limit_is_an_error_not_a_truncation() {
    let result = read_limited(Cursor::new(vec![7_u8; 17]), 16).map(|bytes| bytes.len());
    assert_eq!(
        result.map_err(|e| e.to_string()),
        Err("response is larger than 16 bytes".to_owned())
    );
}

#[test]
fn repos_with_the_same_name_in_one_run_do_not_share_a_folder() {
    let first = Repo::new("same-name");
    let second = Repo::new("same-name");
    first.write("first.txt", "first\n");
    second.write("second.txt", "second\n");
    assert_ne!(first.root(), second.root());
    assert!(first.root().join("first.txt").is_file());
    assert!(second.root().join("second.txt").is_file());
}

#[test]
fn a_folder_left_by_an_earlier_run_is_not_removed_by_a_new_repo() {
    let leftover = Repo(
        velnor_test_support::ScratchDir::adopt(
            std::env::temp_dir().join(format!("velnor-ci-inputs-{}-audit", std::process::id())),
        ),
        None,
    );
    fs::create_dir_all(leftover.root()).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(leftover.root().join("marker.txt"), "left behind\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let repo = Repo::new("audit");
    repo.write("a.txt", "a\n");
    assert!(leftover.root().join("marker.txt").is_file());
}

fn isolated_root(label: &str) -> Repo {
    Repo(fresh_dir("velnor-ci-test-root", label), None)
}

fn sweep_in(root: &Repo) -> PathBuf {
    fresh_dir_in(root.root(), &AtomicU64::new(0), "velnor-ci-inputs", "sweep")
}

fn make(root: &Repo, name: &str) -> PathBuf {
    let folder = root.root().join(name);
    fs::create_dir_all(&folder).unwrap_or_else(|e| unreachable!("{e}"));
    folder
}

#[test]
fn a_folder_of_a_process_that_is_gone_is_removed_and_one_of_a_live_process_is_kept() {
    let root = isolated_root("sweep-gone");
    let stale = make(&root, "velnor-ci-inputs-2000000000-0-stale");
    let init = make(&root, "velnor-ci-inputs-1-0-init");
    let own = make(
        &root,
        &format!("velnor-ci-inputs-{}-live-own", std::process::id()),
    );
    sweep_in(&root);
    assert!(!stale.exists());
    assert!(init.is_dir());
    assert!(own.is_dir());
}

#[test]
fn a_folder_with_no_dash_after_its_pid_is_left_alone() {
    assert_dead(DEAD_PID);
    let root = isolated_root("sweep-bare");
    let folder = make(&root, &format!("velnor-ci-inputs-{DEAD_PID}"));
    sweep_in(&root);
    assert!(folder.is_dir());
}

#[test]
fn a_folder_with_an_empty_rest_after_its_pid_dash_is_left_alone() {
    assert_dead(DEAD_PID);
    let root = isolated_root("sweep-empty");
    let folder = make(&root, &format!("velnor-ci-inputs-{DEAD_PID}-"));
    sweep_in(&root);
    assert!(folder.is_dir());
}

#[test]
fn a_dead_pid_folder_that_only_resembles_the_prefix_is_left_alone() {
    assert_dead(DEAD_PID);
    let root = isolated_root("sweep-resembles");
    let contains = make(&root, &format!("x-velnor-ci-inputs-{DEAD_PID}-a"));
    let longer = make(&root, &format!("velnor-ci-inputs-x-{DEAD_PID}-a"));
    sweep_in(&root);
    assert!(contains.is_dir());
    assert!(longer.is_dir());
}

#[test]
fn a_repo_folder_is_removed_when_the_repo_is_dropped() {
    let root = {
        let repo = Repo::new("dropped");
        repo.write("a.txt", "a\n");
        repo.root().to_path_buf()
    };
    assert!(!root.exists());
}

#[test]
fn a_repo_folder_is_removed_when_a_panic_unwinds_past_a_live_repo() {
    let mut root = None;
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let repo = Repo::new("panicked");
        repo.write("a.txt", "a\n");
        root = Some(repo.root().to_path_buf());
        panic!("unwinding past a live repo");
    }));
    assert!(outcome.is_err());
    let root = root.unwrap_or_else(|| unreachable!("the closure ran"));
    assert!(!root.exists());
}

#[test]
fn a_name_taken_by_a_folder_is_skipped_and_the_folder_is_left_untouched() {
    let root = isolated_root("collision");
    let taken = make(
        &root,
        &format!("velnor-ci-inputs-{}-0-skipme", std::process::id()),
    );
    fs::write(taken.join("marker.txt"), "taken\n").unwrap_or_else(|e| unreachable!("{e}"));
    let counter = AtomicU64::new(0);
    let created = fresh_dir_in(root.root(), &counter, "velnor-ci-inputs", "skipme");
    assert_ne!(created, taken);
    assert!(created.ends_with(format!("velnor-ci-inputs-{}-1-skipme", std::process::id())));
    assert_eq!(
        fs::read_to_string(taken.join("marker.txt")).unwrap_or_default(),
        "taken\n"
    );
}

pub(crate) struct Repo(
    velnor_test_support::ScratchDir,
    Option<velnor_test_support::ScratchDir>,
);

impl Repo {
    pub(crate) fn empty(name: &str) -> Self {
        Self(fresh_dir("velnor-ci-inputs", name), None)
    }

    pub(crate) fn new(name: &str) -> Self {
        let repo = Self::empty(name);
        repo.git(&["init", "--quiet", "--object-format=sha1"]);
        repo.write_unstaged(".gitignore", "/target/\n");
        repo
    }

    pub(crate) fn new_under(parent: &Path, name: &str) -> Self {
        let repo = Self(
            velnor_test_support::ScratchDir::adopt(fresh_dir_in(
                parent,
                &AtomicU64::new(0),
                "velnor-ci-inputs",
                name,
            )),
            None,
        );
        repo.git(&["init", "--quiet", "--object-format=sha1"]);
        repo.write_unstaged(".gitignore", "/target/\n");
        repo
    }

    pub(crate) fn new_under_scratch(parent: velnor_test_support::ScratchDir, name: &str) -> Self {
        let mut repo = Self::new_under(parent.path(), name);
        repo.1 = Some(parent);
        repo
    }

    pub(crate) fn fork(&self, name: &str) -> Self {
        let copy = Self::empty(name);
        copy_tree(&self.0, &copy.0);
        copy
    }

    pub(crate) fn git(&self, args: &[&str]) {
        let status = Command::new("git")
            .arg("-C")
            .arg(self.0.path())
            .args(args)
            .status()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(status.success(), "git {args:?}");
    }

    pub(crate) fn write_unstaged(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap_or_else(|| unreachable!()))
            .unwrap_or_else(|e| unreachable!("{e}"));
        fs::write(path, text).unwrap_or_else(|e| unreachable!("{e}"));
    }

    pub(crate) fn write_all(&self, files: &[(&str, &str)]) {
        for (path, text) in files {
            self.write_unstaged(path, text);
        }
        self.git(&["add", "--all"]);
    }

    pub(crate) fn write(&self, path: &str, text: &str) {
        self.write_all(&[(path, text)]);
    }

    pub(crate) fn commit(&self) {
        self.git(&[
            "-c",
            "user.name=lab",
            "-c",
            "user.email=lab@example.com",
            "-c",
            "commit.gpgsign=false",
            "commit",
            "--quiet",
            "--message",
            "commit",
        ]);
    }

    pub(crate) fn link(&self, target: &str, path: &str) {
        let target = Path::new(target)
            .file_name()
            .unwrap_or_else(|| unreachable!());
        std::os::unix::fs::symlink(target, self.0.join(path))
            .unwrap_or_else(|e| unreachable!("{e}"));
        self.git(&["add", "--all"]);
    }

    pub(crate) fn make_executable(&self, path: &str) {
        fs::set_permissions(self.0.join(path), Permissions::from_mode(0o755))
            .unwrap_or_else(|e| unreachable!("{e}"));
        self.git(&["add", "--all"]);
    }

    pub(crate) fn set_mtime(&self, path: &str, time: SystemTime) {
        File::options()
            .write(true)
            .open(self.0.join(path))
            .and_then(|file| file.set_times(FileTimes::new().set_modified(time)))
            .unwrap_or_else(|e| unreachable!("{e}"));
    }

    pub(crate) fn mtime(&self, path: &str) -> SystemTime {
        fs::metadata(self.0.join(path))
            .and_then(|metadata| metadata.modified())
            .unwrap_or_else(|e| unreachable!("{e}"))
    }

    pub(crate) fn root(&self) -> &Path {
        &self.0
    }
}

fn copy_tree(from: &Path, to: &Path) {
    for entry in fs::read_dir(from).unwrap_or_else(|e| unreachable!("{e}")) {
        let entry = entry.unwrap_or_else(|e| unreachable!("{e}"));
        let path = entry.path();
        let target = to.join(entry.file_name());
        let metadata = fs::symlink_metadata(&path).unwrap_or_else(|e| unreachable!("{e}"));
        let file_type = metadata.file_type();
        if file_type.is_dir() {
            fs::create_dir_all(&target).unwrap_or_else(|e| unreachable!("{e}"));
            copy_tree(&path, &target);
        } else if file_type.is_file() {
            fs::copy(&path, &target).unwrap_or_else(|e| unreachable!("{e}"));
        } else if file_type.is_symlink() {
            let link = fs::read_link(&path).unwrap_or_else(|e| unreachable!("{e}"));
            symlink(&link, &target).unwrap_or_else(|e| unreachable!("{e}"));
        } else if !file_type.is_socket() {
            unreachable!("unsupported file type: {}", path.display());
        }
    }
}

#[test]
fn a_fork_copies_symlinks_as_links_without_reading_their_targets() {
    let from = isolated_root("copy-symlinks");
    let to = isolated_root("copy-symlinks-dest");
    let outside = isolated_root("copy-symlinks-outside");
    fs::write(outside.root().join("secret.txt"), "outside\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    fs::create_dir_all(from.root().join("dir")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(from.root().join("dir/inside.txt"), "inside\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let outside_file = outside.root().join("secret.txt");
    let outside_dir = outside.root().to_path_buf();
    for (name, target) in [
        ("dir/relative-file", PathBuf::from("inside.txt")),
        ("absolute-file", outside_file.clone()),
        ("absolute-dir", outside_dir.clone()),
        ("dangling", PathBuf::from("missing-target")),
        ("relative-dir", PathBuf::from("dir/../dir")),
    ] {
        symlink(&target, from.root().join(name)).unwrap_or_else(|e| unreachable!("{e}"));
    }

    copy_tree(from.root(), to.root());

    for (name, target) in [
        ("dir/relative-file", PathBuf::from("inside.txt")),
        ("absolute-file", outside_file.clone()),
        ("absolute-dir", outside_dir.clone()),
        ("dangling", PathBuf::from("missing-target")),
        ("relative-dir", PathBuf::from("dir/../dir")),
    ] {
        let copied = to.root().join(name);
        let metadata = fs::symlink_metadata(&copied).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(metadata.file_type().is_symlink(), "{name}");
        assert_eq!(
            fs::read_link(&copied).unwrap_or_else(|e| unreachable!("{e}")),
            target,
            "{name}"
        );
    }
    assert_eq!(
        fs::read_to_string(to.root().join("dir/inside.txt"))
            .unwrap_or_else(|e| unreachable!("{e}")),
        "inside\n"
    );
    assert_eq!(
        fs::read_to_string(to.root().join("dir/relative-file"))
            .unwrap_or_else(|e| unreachable!("{e}")),
        "inside\n"
    );

    velnor_test_support::remove_tree(outside.root()).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(
        fs::symlink_metadata(to.root().join("absolute-dir/secret.txt")).is_err(),
        "the target of a directory symlink was copied"
    );
    assert!(fs::symlink_metadata(to.root().join("absolute-file")).is_ok());
}

#[test]
fn a_fork_copies_regular_entries_and_skips_sockets() {
    let from = isolated_root("copy-socket");
    let to = isolated_root("copy-socket-dest");
    fs::create_dir_all(from.root().join("nested")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(from.root().join("kept.txt"), "kept\n").unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(from.root().join("nested/child.txt"), "child\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let listener = std::os::unix::net::UnixListener::bind(from.root().join("fsmonitor.sock"))
        .unwrap_or_else(|e| unreachable!("{e}"));

    copy_tree(from.root(), to.root());

    assert_eq!(
        fs::read_to_string(to.root().join("kept.txt")).unwrap_or_else(|e| unreachable!("{e}")),
        "kept\n"
    );
    assert_eq!(
        fs::read_to_string(to.root().join("nested/child.txt"))
            .unwrap_or_else(|e| unreachable!("{e}")),
        "child\n"
    );
    assert!(fs::symlink_metadata(to.root().join("fsmonitor.sock")).is_err());
    drop(listener);
}

#[test]
fn a_fork_panics_when_a_source_or_destination_entry_cannot_be_copied() {
    let from = isolated_root("copy-failure-source");
    let to = isolated_root("copy-failure-dest");
    let missing = from.root().join("absent");
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        copy_tree(&missing, to.root());
    }));
    assert!(outcome.is_err(), "a missing source was accepted");

    let file_source = isolated_root("copy-failure-file");
    fs::write(file_source.root().join("entry"), "file\n").unwrap_or_else(|e| unreachable!("{e}"));
    fs::create_dir_all(to.root().join("entry")).unwrap_or_else(|e| unreachable!("{e}"));
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        copy_tree(file_source.root(), to.root());
    }));
    assert!(outcome.is_err(), "a file over a directory was accepted");

    let dir_source = isolated_root("copy-failure-dir");
    fs::create_dir_all(dir_source.root().join("entry")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(dir_source.root().join("entry/nested.txt"), "nested\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let occupied = isolated_root("copy-failure-occupied");
    fs::write(occupied.root().join("entry"), "occupied\n").unwrap_or_else(|e| unreachable!("{e}"));
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        copy_tree(dir_source.root(), occupied.root());
    }));
    assert!(outcome.is_err(), "a directory over a file was accepted");
}
