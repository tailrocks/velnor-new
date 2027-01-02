// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::CStr;
use std::io;

#[cfg(target_os = "macos")]
use rustix::fd::AsFd;
use rustix::fd::OwnedFd;
use rustix::fs::Stat;
#[cfg(target_os = "linux")]
use rustix::fs::{AtFlags, Mode, OFlags, openat};
use rustix::io::Errno;

#[cfg(target_os = "linux")]
use super::fsutil::open_source_file;

pub(super) enum ReflinkFailure {
    Unsupported { source: io::Error },
    Failed { source: io::Error },
}

fn classify(error: Errno) -> ReflinkFailure {
    if unsupported(error) {
        ReflinkFailure::Unsupported {
            source: error.into(),
        }
    } else {
        ReflinkFailure::Failed {
            source: error.into(),
        }
    }
}

fn unsupported(error: Errno) -> bool {
    let raw = error.raw_os_error();
    [
        Errno::XDEV,
        Errno::NOTSUP,
        Errno::OPNOTSUPP,
        Errno::NOSYS,
        Errno::INVAL,
    ]
    .iter()
    .any(|known| known.raw_os_error() == raw)
}

#[cfg(target_os = "linux")]
pub(super) fn reflink(
    src_dir: &OwnedFd,
    dst_dir: &OwnedFd,
    name: &CStr,
    stat: &Stat,
) -> Result<(), ReflinkFailure> {
    let src = open_source_file(src_dir, name, stat)
        .map_err(|source| ReflinkFailure::Failed { source })?;
    let dst = openat(
        dst_dir,
        name,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )
    .map_err(|error| ReflinkFailure::Failed {
        source: error.into(),
    })?;
    match rustix::fs::ioctl_ficlone(&dst, &src) {
        Ok(()) => Ok(()),
        Err(error) => {
            drop(dst);
            if let Err(unlink_error) = rustix::fs::unlinkat(dst_dir, name, AtFlags::empty()) {
                return Err(ReflinkFailure::Failed {
                    source: unlink_error.into(),
                });
            }
            Err(classify(error))
        }
    }
}

#[cfg(target_os = "macos")]
pub(super) fn reflink(
    src_dir: &OwnedFd,
    dst_dir: &OwnedFd,
    name: &CStr,
    _stat: &Stat,
) -> Result<(), ReflinkFailure> {
    let flags = velnor_sys::CloneFlags::NOFOLLOW.union(velnor_sys::CloneFlags::NOOWNERCOPY);
    velnor_sys::clonefileat(src_dir.as_fd(), name, dst_dir.as_fd(), name, flags).map_err(|error| {
        let errno = error
            .raw_os_error()
            .map_or_else(|| Errno::from_raw_os_error(0), Errno::from_raw_os_error);
        classify(errno)
    })
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn reflink(
    _src_dir: &OwnedFd,
    _dst_dir: &OwnedFd,
    _name: &CStr,
    _stat: &Stat,
) -> Result<(), ReflinkFailure> {
    Err(ReflinkFailure::Unsupported {
        source: io::Error::from(io::ErrorKind::Unsupported),
    })
}

#[cfg(test)]
mod tests {
    use rustix::io::Errno;

    use super::unsupported;

    #[test]
    fn reflink_refusals_are_classified_as_unsupported_and_other_errors_as_io() {
        for errno in [
            Errno::XDEV,
            Errno::NOTSUP,
            Errno::OPNOTSUPP,
            Errno::NOSYS,
            Errno::INVAL,
        ] {
            assert!(unsupported(errno), "{errno:?}");
        }
        for errno in [
            Errno::ACCESS,
            Errno::NOSPC,
            Errno::NOENT,
            Errno::EXIST,
            Errno::PERM,
            Errno::IO,
        ] {
            assert!(!unsupported(errno), "{errno:?}");
        }
    }
}
