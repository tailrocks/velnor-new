// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};

use velnor_cow::{CowEngine, CowError, CowPolicy, ReceiptV3};

use crate::support::{
    TestResult, in_low_fd_child, make_fifo, run_in_fd_child, run_in_low_fd_child,
};

const DEEP: usize = 300;
const WIDE: usize = 600;

fn build_deep(root: &Path) -> TestResult<PathBuf> {
    fs::create_dir_all(root)?;
    let mut path = root.to_path_buf();
    for _ in 0..DEEP {
        path.push("d");
        fs::create_dir(&path)?;
    }
    Ok(path)
}

fn deep_leaf(root: &Path, leaf: &str) -> PathBuf {
    let mut path = root.to_path_buf();
    for _ in 0..DEEP {
        path.push("d");
    }
    path.push(leaf);
    path
}

fn deep_rel(leaf: &str) -> PathBuf {
    let mut path = PathBuf::new();
    for _ in 0..DEEP {
        path.push("d");
    }
    path.push(leaf);
    path
}

fn clone_wide_and_deep(base: &Path) -> TestResult {
    let wide_src = base.join("wide-src");
    fs::create_dir_all(&wide_src)?;
    for index in 0..WIDE {
        fs::create_dir(wide_src.join(format!("d{index:03}")))?;
    }
    fs::write(wide_src.join("d000/file.txt"), b"wide")?;
    for jobs in [1usize, 4] {
        let dst = base.join(format!("wide-dst-{jobs}"));
        let report = CowEngine::clone_tree(&wide_src, &dst, CowPolicy::Fallback, jobs)?;
        assert_eq!(report.dirs, WIDE as u64, "jobs={jobs}");
        assert!(
            fs::symlink_metadata(dst.join("d599"))?.is_dir(),
            "jobs={jobs}"
        );
        assert_eq!(fs::read(dst.join("d000/file.txt"))?, b"wide", "jobs={jobs}");
    }

    let deep_src = base.join("deep-src");
    let deepest = build_deep(&deep_src)?;
    fs::write(deepest.join("leaf.txt"), b"leaf")?;
    for jobs in [1usize, 4] {
        let dst = base.join(format!("deep-dst-{jobs}"));
        let report = CowEngine::clone_tree(&deep_src, &dst, CowPolicy::Fallback, jobs)?;
        assert_eq!(report.dirs, DEEP as u64, "jobs={jobs}");
        assert_eq!(
            fs::read(deep_leaf(&dst, "leaf.txt"))?,
            b"leaf",
            "jobs={jobs}"
        );
    }
    Ok(())
}

#[test]
fn clone_tree_clones_wide_and_deep_trees_under_256_descriptors() -> TestResult {
    if in_low_fd_child() {
        let dir = tempfile::tempdir()?;
        return clone_wide_and_deep(dir.path());
    }
    run_in_low_fd_child("limits::clone_tree_clones_wide_and_deep_trees_under_256_descriptors")
}

#[test]
fn receipt_of_tree_walks_a_deep_tree_under_256_descriptors() -> TestResult {
    if !in_low_fd_child() {
        return run_in_low_fd_child(
            "limits::receipt_of_tree_walks_a_deep_tree_under_256_descriptors",
        );
    }
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("deep-src");
    let deepest = build_deep(&src)?;
    fs::write(deepest.join("leaf.txt"), b"leaf")?;
    let receipt = ReceiptV3::of_tree(&src)?;
    assert_eq!(receipt.entries().len(), DEEP + 1);
    receipt.verify_tree(&src)?;
    let dst = base.join("deep-dst");
    CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 4)?;
    assert_eq!(ReceiptV3::of_tree(&dst)?, receipt);
    Ok(())
}

#[test]
fn failed_clone_removes_a_deep_tree_under_256_descriptors() -> TestResult {
    if !in_low_fd_child() {
        return run_in_low_fd_child(
            "limits::failed_clone_removes_a_deep_tree_under_256_descriptors",
        );
    }
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("deep-src");
    let deepest = build_deep(&src)?;
    make_fifo(&deepest.join("pipe"))?;
    let expected = deep_rel("pipe");
    for jobs in [1usize, 4] {
        let dst = base.join(format!("deep-dst-{jobs}"));
        match CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, jobs) {
            Err(CowError::UnsupportedEntry { path }) => assert_eq!(path, expected, "jobs={jobs}"),
            other => panic!("expected UnsupportedEntry for jobs={jobs}, got {other:?}"),
        }
        assert!(
            fs::symlink_metadata(&dst).is_err(),
            "destination left behind for jobs={jobs}"
        );
    }
    assert!(fs::symlink_metadata(deep_leaf(&src, "pipe")).is_ok());
    Ok(())
}

const MANY: usize = 1100;

#[test]
fn clone_tree_clamps_jobs_to_fit_the_descriptor_limit() -> TestResult {
    if !in_low_fd_child() {
        return run_in_fd_child(
            "limits::clone_tree_clamps_jobs_to_fit_the_descriptor_limit",
            128,
        );
    }
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("wide-src");
    fs::create_dir_all(&src)?;
    for index in 0..MANY {
        fs::create_dir(src.join(format!("d{index:04}")))?;
    }
    fs::write(src.join("d0000/file.txt"), b"wide")?;
    let dst = base.join("wide-dst");
    let report = CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 64)?;
    assert_eq!(report.dirs, MANY as u64);
    assert_eq!(fs::read(dst.join("d0000/file.txt"))?, b"wide");
    assert!(fs::symlink_metadata(dst.join("d1099"))?.is_dir());
    Ok(())
}
