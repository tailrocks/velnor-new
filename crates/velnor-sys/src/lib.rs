// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#![cfg(target_os = "macos")]

use std::ffi::{CStr, OsStr};
use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, BorrowedFd};
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CloneFlags(u32);

impl CloneFlags {
    pub const NOFOLLOW: Self = Self(0x0001);
    pub const NOOWNERCOPY: Self = Self(0x0002);

    #[must_use]
    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }
}

pub fn clonefileat(
    src_dir: BorrowedFd<'_>,
    src: &CStr,
    dst_dir: BorrowedFd<'_>,
    dst: &CStr,
    flags: CloneFlags,
) -> io::Result<()> {
    // SAFETY: both descriptors are open for the call, both names are valid NUL-terminated strings that outlive it, and clonefileat retains no pointer after returning.
    let status = unsafe {
        libc::clonefileat(
            src_dir.as_raw_fd(),
            src.as_ptr(),
            dst_dir.as_raw_fd(),
            dst.as_ptr(),
            flags.bits(),
        )
    };
    if status == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

pub fn current_dir_of(pid: u32) -> io::Result<PathBuf> {
    let pid = i32::try_from(pid).map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut info = MaybeUninit::<libc::proc_vnodepathinfo>::zeroed();
    let size = i32::try_from(std::mem::size_of::<libc::proc_vnodepathinfo>())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: `info` is a valid writable buffer of `size` bytes for the call, `size` equals the buffer size, and proc_pidinfo writes at most `size` bytes and retains no pointer.
    let written = unsafe {
        libc::proc_pidinfo(
            pid,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            info.as_mut_ptr().cast(),
            size,
        )
    };
    if written != size {
        let error = io::Error::last_os_error();
        return Err(if error.raw_os_error().is_some_and(|code| code != 0) {
            error
        } else {
            io::Error::from(io::ErrorKind::NotFound)
        });
    }
    // SAFETY: proc_pidinfo returned the full requested size, so every field of `info` was initialized.
    let info = unsafe { info.assume_init() };
    let bytes: Vec<u8> = info
        .pvi_cdir
        .vip_path
        .into_iter()
        .flatten()
        .map(i8::cast_unsigned)
        .collect();
    let end = bytes
        .iter()
        .position(|byte| *byte == 0)
        .unwrap_or(bytes.len());
    if end == 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("process {pid} reports an empty working directory"),
        ));
    }
    Ok(PathBuf::from(OsStr::from_bytes(&bytes[..end])))
}

pub fn peer_pid(fd: BorrowedFd<'_>) -> io::Result<u32> {
    let mut pid: libc::pid_t = 0;
    let mut len = libc::socklen_t::try_from(std::mem::size_of::<libc::pid_t>())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    // SAFETY: the descriptor is open for the call, `pid` and `len` are valid writable objects of the sizes getsockopt expects for SOL_LOCAL/LOCAL_PEERPID, and getsockopt retains no pointer.
    let status = unsafe {
        libc::getsockopt(
            fd.as_raw_fd(),
            libc::SOL_LOCAL,
            libc::LOCAL_PEERPID,
            (&raw mut pid).cast(),
            &raw mut len,
        )
    };
    if status != 0 {
        return Err(io::Error::last_os_error());
    }
    u32::try_from(pid).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))
}

#[cfg(test)]
mod tests {
    use std::error::Error;
    use std::ffi::CString;
    use std::fs;
    use std::io::ErrorKind;
    use std::os::fd::AsFd;
    use std::os::unix::fs::symlink;
    use std::os::unix::net::UnixStream;
    use std::path::Path;

    use super::{CloneFlags, clonefileat, current_dir_of, peer_pid};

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
}
