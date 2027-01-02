// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::mem::MaybeUninit;
use std::os::fd::{AsRawFd, BorrowedFd};

pub fn clear_immutable_fd(fd: BorrowedFd<'_>) -> io::Result<()> {
    let mut status = MaybeUninit::<libc::stat>::zeroed();
    // SAFETY: `fd` is open for the call, `status` points to a writable `libc::stat` that fstat initializes, and fstat retains no pointer.
    let code = unsafe { libc::fstat(fd.as_raw_fd(), status.as_mut_ptr()) };
    if code != 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fstat returned 0, so it initialized every field of `status`.
    let flags = unsafe { status.assume_init() }.st_flags;
    set_flags_fd(fd, flags & !(libc::UF_IMMUTABLE | libc::UF_APPEND))
}

fn set_flags_fd(fd: BorrowedFd<'_>, flags: libc::c_uint) -> io::Result<()> {
    // SAFETY: `fd` is open for the call; fchflags takes the descriptor and flags by value and retains no pointer.
    let code = unsafe { libc::fchflags(fd.as_raw_fd(), flags) };
    if code == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}
