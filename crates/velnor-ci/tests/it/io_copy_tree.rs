// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use crate::io::{Repo, copy_tree};

fn root(label: &str) -> Repo {
    Repo::empty(label)
}

#[test]
fn a_fork_copies_symlinks_as_links_without_reading_their_targets() {
    let from = root("copy-symlinks");
    let to = root("copy-symlinks-dest");
    let outside = root("copy-symlinks-outside");
    fs::write(outside.root().join("secret.txt"), "outside\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    fs::create_dir_all(from.root().join("dir")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(from.root().join("dir/inside.txt"), "inside\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let outside_file = outside.root().join("secret.txt");
    let outside_dir = outside.root().to_path_buf();
    let links = [
        ("dir/relative-file", PathBuf::from("inside.txt")),
        ("absolute-file", outside_file.clone()),
        ("absolute-dir", outside_dir),
        ("dangling", PathBuf::from("missing-target")),
        ("relative-dir", PathBuf::from("dir/../dir")),
    ];
    for (name, target) in &links {
        symlink(target, from.root().join(*name)).unwrap_or_else(|e| unreachable!("{e}"));
    }

    copy_tree(from.root(), to.root());

    for (name, target) in &links {
        let copied = to.root().join(name);
        let metadata = fs::symlink_metadata(&copied).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(metadata.file_type().is_symlink(), "{name}");
        assert_eq!(
            fs::read_link(&copied).unwrap_or_else(|e| unreachable!("{e}")),
            target.as_path(),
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
    let from = root("copy-socket");
    let to = root("copy-socket-dest");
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
    let from = root("copy-failure-source");
    let to = root("copy-failure-dest");
    let missing = from.root().join("absent");
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        copy_tree(&missing, to.root());
    }));
    assert!(outcome.is_err(), "a missing source was accepted");

    let file_source = root("copy-failure-file");
    fs::write(file_source.root().join("entry"), "file\n").unwrap_or_else(|e| unreachable!("{e}"));
    fs::create_dir_all(to.root().join("entry")).unwrap_or_else(|e| unreachable!("{e}"));
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        copy_tree(file_source.root(), to.root());
    }));
    assert!(outcome.is_err(), "a file over a directory was accepted");

    let dir_source = root("copy-failure-dir");
    fs::create_dir_all(dir_source.root().join("entry")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(dir_source.root().join("entry/nested.txt"), "nested\n")
        .unwrap_or_else(|e| unreachable!("{e}"));
    let occupied = root("copy-failure-occupied");
    fs::write(occupied.root().join("entry"), "occupied\n").unwrap_or_else(|e| unreachable!("{e}"));
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        copy_tree(dir_source.root(), occupied.root());
    }));
    assert!(outcome.is_err(), "a directory over a file was accepted");
}
