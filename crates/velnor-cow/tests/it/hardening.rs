// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use velnor_cow::{CowEngine, CowError, CowPolicy};

use crate::support::{TestResult, write};

fn mode_of(path: &Path) -> TestResult<u32> {
    Ok(fs::symlink_metadata(path)?.permissions().mode() & 0o7777)
}

#[test]
fn clone_tree_drops_setuid_and_setgid_bits_from_files_and_directories() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let (src, dst) = (base.join("src"), base.join("dst"));
    write(&src, "setuid.bin", b"setuid")?;
    write(&src, "setgid.bin", b"setgid")?;
    write(&src, "both.bin", b"both")?;
    write(&src, "shared-dir/file.txt", b"payload")?;
    fs::set_permissions(src.join("setuid.bin"), Permissions::from_mode(0o4755))?;
    fs::set_permissions(src.join("setgid.bin"), Permissions::from_mode(0o2755))?;
    fs::set_permissions(src.join("both.bin"), Permissions::from_mode(0o6755))?;
    fs::set_permissions(src.join("shared-dir"), Permissions::from_mode(0o2755))?;

    CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 2)?;
    for rel in ["setuid.bin", "setgid.bin", "both.bin", "shared-dir"] {
        let source_mode = mode_of(&src.join(rel))?;
        let cloned_mode = mode_of(&dst.join(rel))?;
        assert_eq!(cloned_mode & 0o6000, 0, "{rel} retained set-id bits");
        assert_eq!(cloned_mode & 0o777, source_mode & 0o777, "{rel}");
    }
    assert_ne!(mode_of(&src.join("setuid.bin"))? & 0o4000, 0);
    assert_ne!(mode_of(&src.join("setgid.bin"))? & 0o2000, 0);
    assert_ne!(mode_of(&src.join("both.bin"))? & 0o6000, 0);
    Ok(())
}

#[test]
fn clone_tree_refuses_destinations_inside_the_source_tree() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    write(&src, "one.txt", b"one")?;

    let direct = src.join("copy");
    match CowEngine::clone_tree(&src, &direct, CowPolicy::Fallback, 2) {
        Err(CowError::DestinationInsideSource { src: from, dst: to }) => {
            assert_eq!(from, src);
            assert_eq!(to, direct);
        }
        other => panic!("expected DestinationInsideSource, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&direct).is_err());

    let link = base.join("src-link");
    symlink(&src, &link)?;
    let through_link = link.join("copy");
    match CowEngine::clone_tree(&src, &through_link, CowPolicy::Fallback, 2) {
        Err(CowError::DestinationInsideSource { .. }) => {}
        other => panic!("expected DestinationInsideSource through symlink, got {other:?}"),
    }
    assert!(fs::symlink_metadata(src.join("copy")).is_err());

    let nested_src = src.join("nested");
    write(&nested_src, "two.txt", b"two")?;
    let nested_dst = nested_src.join("deeper").join("copy");
    match CowEngine::clone_tree(&src, &nested_dst, CowPolicy::Fallback, 2) {
        Err(CowError::DestinationInsideSource { .. }) => {}
        other => panic!("expected DestinationInsideSource for nested destination, got {other:?}"),
    }
    assert!(fs::symlink_metadata(nested_src.join("deeper")).is_err());
    Ok(())
}

#[test]
fn clone_tree_clamps_out_of_range_worker_counts() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    write(&src, "a.txt", b"alpha")?;
    write(&src, "dir/b.txt", b"beta")?;
    for jobs in [0usize, usize::MAX] {
        let dst = base.join(format!("dst-{jobs}"));
        let report = CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, jobs)?;
        assert_eq!(report.files_cloned + report.files_copied, 2);
        assert_eq!(report.dirs, 1);
        assert_eq!(fs::read(dst.join("dir/b.txt"))?, b"beta");
    }
    Ok(())
}
