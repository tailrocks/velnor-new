// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, File, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, SystemTime};

use velnor_cow::{CowEngine, CowPolicy};

use crate::support::{TestResult, assert_trees_equal, fs_reflinks, write};

#[test]
fn clone_tree_reproduces_metadata_and_isolates_writes_and_chmod() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let (src, dst) = (base.join("src"), base.join("dst"));
    fs::create_dir_all(src.join("empty-dir"))?;
    write(&src, "top.txt", b"top")?;
    write(&src, "a/mid.bin", &(0..=255u8).collect::<Vec<_>>())?;
    write(&src, "a/b/leaf.txt", b"leaf")?;

    let epoch = SystemTime::UNIX_EPOCH + Duration::from_secs(1_600_000_000);
    for (rel, mode) in [
        ("top.txt", 0o604),
        ("a/mid.bin", 0o640),
        ("a/b/leaf.txt", 0o664),
        ("empty-dir", 0o750),
        ("a/b", 0o751),
        ("a", 0o755),
        ("", 0o755),
    ] {
        let path = if rel.is_empty() {
            src.clone()
        } else {
            src.join(rel)
        };
        fs::set_permissions(&path, Permissions::from_mode(mode))?;
        let stamp = epoch - Duration::from_secs(u64::try_from(rel.len()).unwrap_or(0));
        File::options()
            .write(path.is_file())
            .read(path.is_dir())
            .open(&path)?
            .set_modified(stamp)?;
    }
    fs::set_permissions(src.join("top.txt"), Permissions::from_mode(0o604))?;

    let reflinks = fs_reflinks(base)?;
    let report = CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 4)?;
    if reflinks {
        assert_eq!(report.files_cloned, 3);
        assert_eq!(report.files_copied, 0);
        assert_eq!(report.bytes_cloned, 263);
        assert_eq!(report.bytes_copied, 0);
    } else {
        assert_eq!(report.files_cloned, 0);
        assert_eq!(report.files_copied, 3);
        assert_eq!(report.bytes_cloned, 0);
        assert_eq!(report.bytes_copied, 263);
    }
    assert_eq!(report.dirs, 3);
    assert_eq!(report.symlinks, 0);
    assert_eq!(report.sockets_skipped, 0);
    assert_trees_equal(&src, &dst)?;

    fs::write(dst.join("top.txt"), b"changed top")?;
    fs::write(dst.join("a/mid.bin"), b"")?;
    fs::write(dst.join("a/new.txt"), b"new")?;
    fs::remove_file(dst.join("a/b/leaf.txt"))?;
    fs::set_permissions(dst.join("top.txt"), Permissions::from_mode(0o777))?;
    fs::set_permissions(dst.join("a"), Permissions::from_mode(0o700))?;

    assert_eq!(fs::read(src.join("top.txt"))?, b"top");
    assert_eq!(fs::read(src.join("a/mid.bin"))?.len(), 256);
    assert_eq!(fs::read(src.join("a/b/leaf.txt"))?, b"leaf");
    assert!(fs::symlink_metadata(src.join("a/new.txt")).is_err());
    assert_eq!(
        fs::symlink_metadata(src.join("top.txt"))?
            .permissions()
            .mode()
            & 0o7777,
        0o604
    );
    assert_eq!(
        fs::symlink_metadata(src.join("a"))?.permissions().mode() & 0o7777,
        0o755
    );
    Ok(())
}
