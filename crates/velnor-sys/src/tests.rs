// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::ffi::CString;
use std::fs;
use std::io::ErrorKind;
use std::os::fd::AsFd;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixStream;
use std::path::Path;

use super::{
    CloneFlags, clear_immutable_fd, clear_immutable_path, clonefileat, current_dir_of, peer_pid,
};

type TestResult<T = ()> = Result<T, Box<dyn Error>>;

fn cstr(path: &Path) -> CString {
    CString::new(path.to_str().expect("utf-8 path")).expect("no interior nul")
}

fn clone(root: &Path, src: &str, dst: &str) -> std::io::Result<()> {
    let handle = std::fs::File::open(root)?;
    clonefileat(
        handle.as_fd(),
        &cstr(Path::new(src)),
        handle.as_fd(),
        &cstr(Path::new(dst)),
        CloneFlags::NOFOLLOW.union(CloneFlags::NOOWNERCOPY),
    )
}

#[test]
fn clonefileat_clones_content_and_writes_stay_isolated() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    fs::write(root.join("source"), b"shared extents")?;
    clone(root, "source", "clone")?;
    assert_eq!(fs::read(root.join("clone"))?, b"shared extents");
    fs::write(root.join("clone"), b"rewritten")?;
    assert_eq!(fs::read(root.join("source"))?, b"shared extents");
    assert_eq!(fs::read(root.join("clone"))?, b"rewritten");
    Ok(())
}

#[test]
fn clonefileat_with_nofollow_preserves_a_symlink_and_refuses_existing_targets() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    symlink("somewhere/else", root.join("link"))?;
    clone(root, "link", "clone")?;
    assert!(
        fs::symlink_metadata(root.join("clone"))?
            .file_type()
            .is_symlink()
    );
    assert_eq!(
        fs::read_link(root.join("clone"))?,
        Path::new("somewhere/else")
    );

    fs::write(root.join("file"), b"data")?;
    fs::write(root.join("target"), b"keep")?;
    fs::write(root.join("taken"), b"keep")?;
    let error = clone(root, "file", "taken").expect_err("existing destination");
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert_eq!(fs::read(root.join("taken"))?, b"keep");

    symlink("target", root.join("link-taken"))?;
    let error = clone(root, "file", "link-taken").expect_err("existing symlink destination");
    assert_eq!(error.kind(), ErrorKind::AlreadyExists);
    assert!(
        fs::symlink_metadata(root.join("link-taken"))?
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read_link(root.join("link-taken"))?, Path::new("target"));
    assert_eq!(fs::read(root.join("target"))?, b"keep");
    Ok(())
}

#[test]
fn peer_pid_reports_the_unix_peer_process() -> TestResult {
    let (left, _right) = UnixStream::pair()?;
    assert_eq!(peer_pid(left.as_fd())?, std::process::id());
    let dir = tempfile::tempdir()?;
    let file = fs::File::open(dir.path().join("."))?;
    assert!(peer_pid(file.as_fd()).is_err());
    Ok(())
}

#[test]
fn current_dir_of_reports_this_process_and_rejects_a_missing_process() -> TestResult {
    let expected = std::env::current_dir()?.canonicalize()?;
    assert_eq!(
        current_dir_of(std::process::id())?.canonicalize()?,
        expected
    );
    let missing = u32::try_from(i32::MAX).expect("fits");
    assert!(current_dir_of(missing).is_err());
    Ok(())
}

#[test]
fn current_dir_of_reports_another_process_in_its_own_directory() -> TestResult {
    let mut child = std::process::Command::new("/bin/sleep")
        .arg("30")
        .current_dir("/")
        .spawn()?;
    let reported = current_dir_of(child.id());
    let _ = child.kill();
    let _ = child.wait();
    assert_eq!(reported?, Path::new("/"));
    Ok(())
}

fn set_uchg(path: &Path) {
    let path = cstr(path);
    // SAFETY: `path` is a valid NUL-terminated string that outlives the call; lchflags reads it during the call and retains no pointer.
    let status = unsafe { libc::lchflags(path.as_ptr(), libc::UF_IMMUTABLE) };
    assert_eq!(status, 0, "lchflags failed");
}

#[test]
fn clear_immutable_helpers_remove_uchg_from_files_and_symlinks() -> TestResult {
    let dir = tempfile::tempdir()?;
    let root = dir.path();
    let file = root.join("locked");
    fs::write(&file, b"payload")?;
    set_uchg(&file);
    assert!(fs::remove_file(&file).is_err());
    clear_immutable_path(&cstr(&file))?;
    fs::write(&file, b"rewritten")?;

    set_uchg(&file);
    let handle = fs::File::open(&file)?;
    clear_immutable_fd(handle.as_fd())?;
    fs::remove_file(&file)?;

    let target = root.join("target");
    fs::write(&target, b"target")?;
    let link = root.join("link");
    symlink("target", &link)?;
    set_uchg(&link);
    clear_immutable_path(&cstr(&link))?;
    fs::remove_file(&link)?;
    assert_eq!(fs::read(&target)?, b"target");
    Ok(())
}
