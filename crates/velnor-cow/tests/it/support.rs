// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
#[cfg(any(target_os = "linux", target_os = "macos"))]
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) type TestResult<T = ()> = Result<T, Box<dyn Error>>;

const LOW_FD_ENV: &str = "VELNOR_COW_LOW_FD_CHILD";

#[cfg(any(target_os = "linux", target_os = "macos"))]
static PROBE_COUNTER: AtomicU64 = AtomicU64::new(0);

pub(crate) fn write(root: &Path, rel: &str, bytes: &[u8]) -> TestResult {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, bytes)?;
    Ok(())
}

pub(crate) fn make_fifo(path: &Path) -> TestResult {
    let status = Command::new("mkfifo").arg(path).status()?;
    assert!(status.success(), "mkfifo failed for {}", path.display());
    Ok(())
}

pub(crate) fn in_low_fd_child() -> bool {
    std::env::var_os(LOW_FD_ENV).is_some()
}

pub(crate) fn run_in_low_fd_child(test_name: &str) -> TestResult {
    run_in_fd_child(test_name, 256)
}

pub(crate) fn run_in_fd_child(test_name: &str, limit: u32) -> TestResult {
    let exe = std::env::current_exe()?;
    let output = Command::new("sh")
        .arg("-c")
        .arg(format!(
            "ulimit -n {limit} && exec \"$0\" --exact \"$1\" --nocapture"
        ))
        .arg(&exe)
        .arg(test_name)
        .env(LOW_FD_ENV, "1")
        .output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() || !stdout.contains("1 passed") {
        return Err(format!(
            "fd-limit child for {test_name} failed with {}\nstdout:\n{stdout}\nstderr:\n{}",
            output.status,
            String::from_utf8_lossy(&output.stderr)
        )
        .into());
    }
    Ok(())
}

fn kind(meta: &fs::Metadata) -> u8 {
    let file_type = meta.file_type();
    if file_type.is_symlink() {
        0
    } else if file_type.is_dir() {
        1
    } else if file_type.is_file() {
        2
    } else {
        3
    }
}

pub(crate) fn assert_trees_equal(src: &Path, dst: &Path) -> TestResult {
    let left = fs::symlink_metadata(src)?;
    let right = fs::symlink_metadata(dst)?;
    assert_eq!(kind(&left), kind(&right), "{}", src.display());
    if left.file_type().is_symlink() {
        assert_eq!(
            fs::read_link(src)?,
            fs::read_link(dst)?,
            "{}",
            src.display()
        );
        return Ok(());
    }
    assert_eq!(
        left.permissions().mode(),
        right.permissions().mode(),
        "mode {}",
        src.display()
    );
    assert_eq!(
        left.modified()?,
        right.modified()?,
        "mtime {}",
        src.display()
    );
    if left.is_dir() {
        let mut names: Vec<_> = fs::read_dir(src)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<Result<_, _>>()?;
        let mut other: Vec<_> = fs::read_dir(dst)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<Result<_, _>>()?;
        names.sort();
        other.sort();
        assert_eq!(names, other, "entries {}", src.display());
        for name in names {
            assert_trees_equal(&src.join(&name), &dst.join(&name))?;
        }
    } else {
        assert_eq!(fs::read(src)?, fs::read(dst)?, "content {}", src.display());
    }
    Ok(())
}

pub(crate) fn sorted_names(dir: &Path) -> TestResult<Vec<String>> {
    let mut names: Vec<String> = fs::read_dir(dir)?
        .map(|entry| {
            entry?
                .file_name()
                .into_string()
                .map_err(|_| "non-utf8 name".into())
        })
        .collect::<Result<_, Box<dyn Error>>>()?;
    names.sort();
    Ok(names)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn probe_name(prefix: &str) -> String {
    let serial = PROBE_COUNTER.fetch_add(1, Ordering::Relaxed);
    format!(".{prefix}-{}-{serial}", std::process::id())
}

#[cfg(target_os = "linux")]
pub(crate) fn fs_reflinks(path: &Path) -> TestResult<bool> {
    use rustix::fs::{CWD, Mode, OFlags, ioctl_ficlone, openat};

    let probe = tempfile::NamedTempFile::new_in(path)?;
    fs::write(probe.path(), b"reflink probe")?;
    let dst_path = path.join(probe_name("reflink-dst"));
    let dst = openat(
        CWD,
        &dst_path,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )?;
    let result = ioctl_ficlone(&dst, probe.as_file());
    drop(dst);
    let _ = fs::remove_file(&dst_path);
    match result {
        Ok(()) => Ok(true),
        Err(error) => {
            let raw = error.raw_os_error();
            let known = [
                rustix::io::Errno::XDEV,
                rustix::io::Errno::NOTSUP,
                rustix::io::Errno::OPNOTSUPP,
                rustix::io::Errno::NOSYS,
                rustix::io::Errno::INVAL,
            ]
            .iter()
            .any(|selector| selector.raw_os_error() == raw);
            if known { Ok(false) } else { Err(error.into()) }
        }
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn fs_reflinks(path: &Path) -> TestResult<bool> {
    use std::ffi::CString;
    use std::os::fd::AsFd;
    use std::os::unix::ffi::OsStrExt;

    let probe = tempfile::NamedTempFile::new_in(path)?;
    fs::write(probe.path(), b"reflink probe")?;
    let dst_name = probe_name("reflink-dst");
    let dir = fs::File::open(path)?;
    let src = CString::new(
        probe
            .path()
            .file_name()
            .ok_or("probe file has no name")?
            .as_bytes(),
    )?;
    let dst = CString::new(dst_name.as_bytes())?;
    let flags = velnor_sys::CloneFlags::NOFOLLOW.union(velnor_sys::CloneFlags::NOOWNERCOPY);
    let result = velnor_sys::clonefileat(dir.as_fd(), &src, dir.as_fd(), &dst, flags);
    let _ = fs::remove_file(path.join(&dst_name));
    match result {
        Ok(()) => Ok(true),
        Err(error) => {
            let raw = error.raw_os_error();
            let known = [
                rustix::io::Errno::XDEV,
                rustix::io::Errno::NOTSUP,
                rustix::io::Errno::OPNOTSUPP,
                rustix::io::Errno::NOSYS,
                rustix::io::Errno::INVAL,
            ]
            .iter()
            .any(|selector| Some(selector.raw_os_error()) == raw);
            if known { Ok(false) } else { Err(error.into()) }
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn fs_reflinks(_path: &Path) -> TestResult<bool> {
    Err("reflink capability detection is unsupported on this platform".into())
}
