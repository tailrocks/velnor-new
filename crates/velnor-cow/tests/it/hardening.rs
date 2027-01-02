// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use velnor_cow::{CowEngine, CowError, CowPolicy};

use crate::support::{TestResult, write};

fn mode_of(path: &Path) -> TestResult<u32> {
    Ok(fs::symlink_metadata(path)?.permissions().mode() & 0o7777)
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut raw = path.as_os_str().to_os_string();
    raw.push(suffix);
    PathBuf::from(raw)
}

struct RestoreMode(PathBuf, u32);

impl Drop for RestoreMode {
    fn drop(&mut self) {
        let _ = fs::set_permissions(&self.0, Permissions::from_mode(self.1));
    }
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

#[test]
fn clone_tree_refuses_trailing_slash_symlinks_into_the_source_tree() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    write(&src, "one.txt", b"one")?;
    let target = src.join("copy");
    let link = base.join("link");
    symlink(&target, &link)?;
    let chain = base.join("chain");
    symlink("link", &chain)?;
    let slashed = with_suffix(&link, "/");
    let chained = with_suffix(&chain, "/");
    fs::set_permissions(&src, Permissions::from_mode(0o555))?;
    let _restore_src = RestoreMode(src.clone(), 0o755);

    for dst in [&slashed, &chained] {
        match CowEngine::clone_tree(&src, dst, CowPolicy::Fallback, 2) {
            Err(CowError::DestinationInsideSource { src: from, dst: to }) => {
                assert_eq!(from, src, "{}", dst.display());
                assert_eq!(&to, dst);
            }
            other => panic!(
                "expected DestinationInsideSource for {}, got {other:?}",
                dst.display()
            ),
        }
        assert!(fs::symlink_metadata(&target).is_err(), "{}", dst.display());
    }
    assert!(fs::symlink_metadata(&link)?.file_type().is_symlink());
    assert!(fs::symlink_metadata(&chain)?.file_type().is_symlink());

    let dotted = with_suffix(&link, "/.");
    match CowEngine::clone_tree(&src, &dotted, CowPolicy::Fallback, 2) {
        Err(CowError::DestinationExists { path }) => assert_eq!(path, dotted),
        other => panic!("expected DestinationExists for {dotted:?}, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&target).is_err());

    let missing = base.join("missing");
    let missing_dotted = with_suffix(&missing, "/.");
    match CowEngine::clone_tree(&src, &missing_dotted, CowPolicy::Fallback, 2) {
        Err(CowError::Io { path, .. }) => assert_eq!(path, missing_dotted),
        other => panic!("expected Io for {missing_dotted:?}, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&missing).is_err());

    let real = base.join("real-dst");
    let outside = base.join("outside-link");
    symlink(&real, &outside)?;
    let refused = with_suffix(&outside, "/");
    match CowEngine::clone_tree(&src, &refused, CowPolicy::Fallback, 2) {
        Err(CowError::DestinationExists { path }) => assert_eq!(path, refused),
        other => panic!("expected DestinationExists for {refused:?}, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&real).is_err());
    assert!(fs::symlink_metadata(&outside)?.file_type().is_symlink());

    fs::set_permissions(&src, Permissions::from_mode(0o755))?;
    let plain = with_suffix(&base.join("plain"), "/");
    let report = CowEngine::clone_tree(&src, &plain, CowPolicy::Fallback, 2)?;
    assert_eq!(report.files_cloned + report.files_copied, 1);
    assert_eq!(fs::read(base.join("plain/one.txt"))?, b"one");
    Ok(())
}

#[test]
fn clone_tree_creates_and_cleans_up_inside_a_write_only_parent() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let dropbox = base.join("dropbox");
    fs::create_dir(&dropbox)?;
    fs::set_permissions(&dropbox, Permissions::from_mode(0o333))?;
    let _restore = RestoreMode(dropbox.clone(), 0o755);

    let src = base.join("src");
    write(&src, "one.txt", b"one")?;
    let dst = dropbox.join("dst");
    let report = CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 2)?;
    assert_eq!(report.files_cloned + report.files_copied, 1);
    assert_eq!(fs::read(dst.join("one.txt"))?, b"one");

    let failing = base.join("failing");
    write(&failing, "nested/keep.txt", b"keep")?;
    let pipe = failing.join("pipe");
    let status = std::process::Command::new("mkfifo").arg(&pipe).status()?;
    assert!(status.success(), "mkfifo failed");
    let refused = dropbox.join("refused");
    match CowEngine::clone_tree(&failing, &refused, CowPolicy::Fallback, 2) {
        Err(CowError::UnsupportedEntry { path }) => assert_eq!(path, PathBuf::from("pipe")),
        other => panic!("expected UnsupportedEntry, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&refused).is_err());
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn clone_tree_refuses_a_destination_inside_a_bind_mount_of_a_source_subdirectory() -> TestResult {
    use std::process::Command;

    struct Unmount(PathBuf);

    impl Drop for Unmount {
        fn drop(&mut self) {
            let _ = Command::new("umount").arg(&self.0).status();
        }
    }

    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    write(&src, "sub/keep.txt", b"keep")?;
    write(&src, "top.txt", b"top")?;
    let mount = base.join("mount");
    fs::create_dir(&mount)?;
    let output = Command::new("mount")
        .arg("--bind")
        .arg(src.join("sub"))
        .arg(&mount)
        .output()?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(
            ["must be superuser", "root", "Operation not permitted"]
                .iter()
                .any(|hint| stderr.contains(hint)),
            "mount --bind failed unexpectedly: {stderr}"
        );
        return Ok(());
    }
    let _unmount = Unmount(mount.clone());
    let dst = mount.join("copy");
    match CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 4) {
        Err(CowError::DestinationInsideSource { src: from, dst: to }) => {
            assert_eq!(from, src);
            assert_eq!(to, dst);
        }
        other => panic!("expected DestinationInsideSource, got {other:?}"),
    }
    assert!(fs::symlink_metadata(src.join("sub/copy")).is_err());
    assert!(fs::symlink_metadata(&dst).is_err());
    assert_eq!(fs::read(src.join("sub/keep.txt"))?, b"keep");
    assert_eq!(fs::read(src.join("top.txt"))?, b"top");
    Ok(())
}
