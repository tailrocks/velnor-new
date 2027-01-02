// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::Path;

use velnor_cow::{CowEngine, CowError, CowPolicy, ReceiptV3};

use crate::support::{TestResult, assert_trees_equal, fs_reflinks, write};

fn fixture(root: &Path) -> TestResult {
    write(root, "a.txt", b"alpha")?;
    write(root, "dir/b.txt", b"beta")?;
    symlink("a.txt", root.join("link"))?;
    Ok(())
}

fn assert_file_refusal(result: Result<velnor_cow::CloneReport, CowError>) -> TestResult {
    match result {
        Err(CowError::ReflinkUnsupported { path, .. }) => {
            assert!(
                path == Path::new("a.txt") || path == Path::new("dir/b.txt"),
                "{}",
                path.display()
            );
            Ok(())
        }
        other => Err(format!("expected ReflinkUnsupported, got {other:?}").into()),
    }
}

#[test]
fn reflink_policy_follows_the_filesystem_capability() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    fixture(&src)?;
    let reflinks = fs_reflinks(base)?;
    let strict_dst = base.join("strict");
    let strict = CowEngine::clone_tree(&src, &strict_dst, CowPolicy::StrictReflink, 2);
    if reflinks {
        let report = strict?;
        assert_eq!(report.files_cloned, 2);
        assert_eq!(report.files_copied, 0);
        assert_eq!(report.bytes_cloned, 9);
        assert_eq!(report.bytes_copied, 0);
        assert_eq!(report.dirs, 1);
        assert_eq!(report.symlinks, 1);
        assert_trees_equal(&src, &strict_dst)?;
    } else {
        assert_file_refusal(strict)?;
        assert!(fs::symlink_metadata(&strict_dst).is_err());
    }

    let fallback_dst = base.join("fallback");
    let report = CowEngine::clone_tree(&src, &fallback_dst, CowPolicy::Fallback, 2)?;
    if reflinks {
        assert_eq!(report.files_cloned, 2);
        assert_eq!(report.files_copied, 0);
        assert_eq!(report.bytes_cloned, 9);
        assert_eq!(report.bytes_copied, 0);
    } else {
        assert_eq!(report.files_cloned, 0);
        assert_eq!(report.files_copied, 2);
        assert_eq!(report.bytes_cloned, 0);
        assert_eq!(report.bytes_copied, 9);
    }
    assert_eq!(report.dirs, 1);
    assert_eq!(report.symlinks, 1);
    assert_trees_equal(&src, &fallback_dst)?;
    assert_eq!(
        ReceiptV3::of_tree(&src)?,
        ReceiptV3::of_tree(&fallback_dst)?
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn strict_reflink_refuses_tmpfs_and_cross_device_targets_while_fallback_copies() -> TestResult {
    let shm = Path::new("/dev/shm");
    assert!(
        shm.is_dir(),
        "/dev/shm is required for the unsupported-reflink test"
    );
    assert!(!fs_reflinks(shm)?, "/dev/shm must not support reflink");
    let shared = tempfile::tempdir_in(shm)?;

    let src = shared.path().join("src");
    fixture(&src)?;
    let strict = shared.path().join("strict");
    assert_file_refusal(CowEngine::clone_tree(
        &src,
        &strict,
        CowPolicy::StrictReflink,
        2,
    ))?;
    assert!(fs::symlink_metadata(&strict).is_err());
    let copy = shared.path().join("copy");
    let report = CowEngine::clone_tree(&src, &copy, CowPolicy::Fallback, 2)?;
    assert_eq!(report.files_copied, 2);
    assert_eq!(report.files_cloned, 0);
    assert_eq!(report.bytes_copied, 9);
    assert_trees_equal(&src, &copy)?;

    let local = tempfile::tempdir()?;
    let local_src = local.path().join("src");
    fixture(&local_src)?;
    let cross_strict = shared.path().join("cross-strict");
    assert_file_refusal(CowEngine::clone_tree(
        &local_src,
        &cross_strict,
        CowPolicy::StrictReflink,
        2,
    ))?;
    assert!(fs::symlink_metadata(&cross_strict).is_err());
    let cross_copy = shared.path().join("cross-copy");
    let report = CowEngine::clone_tree(&local_src, &cross_copy, CowPolicy::Fallback, 2)?;
    assert_eq!(report.files_copied, 2);
    assert_eq!(report.files_cloned, 0);
    assert_eq!(report.bytes_copied, 9);
    assert_trees_equal(&local_src, &cross_copy)?;
    assert_eq!(
        ReceiptV3::of_tree(&local_src)?,
        ReceiptV3::of_tree(&cross_copy)?
    );
    Ok(())
}
