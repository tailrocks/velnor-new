// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use velnor_cow::{CowEngine, CowError, CowPolicy};

use crate::support::{TestResult, write};

fn make_fifo(path: &Path) -> TestResult {
    let status = std::process::Command::new("mkfifo").arg(path).status()?;
    assert!(status.success(), "mkfifo failed for {}", path.display());
    Ok(())
}

#[test]
fn clone_tree_refuses_existing_directories_and_symlinks() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    write(&src, "file.txt", b"data")?;

    let existing = base.join("existing");
    write(&existing, "keep.txt", b"keep")?;
    match CowEngine::clone_tree(&src, &existing, CowPolicy::Fallback, 2) {
        Err(CowError::DestinationExists { path }) => assert_eq!(path, existing),
        other => panic!("expected DestinationExists, got {other:?}"),
    }
    assert_eq!(fs::read(existing.join("keep.txt"))?, b"keep");
    assert!(fs::symlink_metadata(existing.join("file.txt")).is_err());

    let target = base.join("target");
    write(&target, "keep.txt", b"keep")?;
    let linked = base.join("linked");
    symlink(&target, &linked)?;
    match CowEngine::clone_tree(&src, &linked, CowPolicy::Fallback, 2) {
        Err(CowError::DestinationExists { path }) => assert_eq!(path, linked),
        other => panic!("expected DestinationExists, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&linked)?.file_type().is_symlink());
    assert_eq!(fs::read(target.join("keep.txt"))?, b"keep");
    assert!(fs::symlink_metadata(target.join("file.txt")).is_err());
    Ok(())
}

#[test]
fn clone_tree_removes_the_destination_when_an_entry_is_unsupported() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let (src, dst) = (base.join("src"), base.join("dst"));
    for index in 0..64 {
        write(
            &src,
            &format!("dir-{}/file-{index}.txt", index % 8),
            b"payload",
        )?;
    }
    make_fifo(&src.join("pipe"))?;

    match CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 8) {
        Err(CowError::UnsupportedEntry { path }) => assert_eq!(path, Path::new("pipe")),
        other => panic!("expected UnsupportedEntry, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&dst).is_err());
    assert!(fs::symlink_metadata(src.join("pipe")).is_ok());
    assert_eq!(fs::read(src.join("dir-0/file-0.txt"))?, b"payload");
    Ok(())
}

#[test]
fn clone_tree_reports_missing_sources_and_missing_destination_parents() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let missing_src = base.join("missing-src");
    let dst = base.join("dst");
    match CowEngine::clone_tree(&missing_src, &dst, CowPolicy::Fallback, 2) {
        Err(CowError::Io { path, .. }) => assert_eq!(path, missing_src),
        other => panic!("expected Io for a missing source, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&dst).is_err());

    let src = base.join("src");
    write(&src, "file.txt", b"data")?;
    let orphan = base.join("missing-parent").join("dst");
    match CowEngine::clone_tree(&src, &orphan, CowPolicy::Fallback, 2) {
        Err(CowError::Io { path, .. }) => assert_eq!(path, orphan),
        other => panic!("expected Io for a missing destination parent, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&orphan).is_err());
    Ok(())
}
