// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::os::fd::{AsRawFd, BorrowedFd};

pub fn peer_pid(fd: BorrowedFd<'_>) -> io::Result<u32> {
    let mut pid: libc::pid_t = 0;
    let expected = libc::socklen_t::try_from(std::mem::size_of::<libc::pid_t>())
        .map_err(|_| io::Error::from(io::ErrorKind::InvalidInput))?;
    let mut len = expected;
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
    if len != expected {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "LOCAL_PEERPID returned an unexpected length",
        ));
    }
    u32::try_from(pid).map_err(|_| io::Error::from(io::ErrorKind::InvalidData))
}
