// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::os::fd::BorrowedFd;
use std::sync::{Mutex, MutexGuard, PoisonError};

use rustix::io::{FdFlags, fcntl_getfd, fcntl_setfd};

static SPAWN: Mutex<()> = Mutex::new(());

pub(crate) fn guard() -> MutexGuard<'static, ()> {
    SPAWN.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn run<T>(call: impl FnOnce() -> T) -> T {
    let _guard = guard();
    call()
}

pub(crate) fn spawn<T>(
    fds: &[BorrowedFd<'_>],
    call: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    let _guard = guard();
    let mut handles = Vec::with_capacity(fds.len());
    for fd in fds {
        let flags = fcntl_getfd(*fd).map_err(io::Error::from)?;
        handles.push((*fd, flags));
    }
    for (index, (fd, _)) in handles.iter().enumerate() {
        if let Err(error) = fcntl_setfd(*fd, FdFlags::empty()) {
            let _ = restore(&handles[..index]);
            return Err(error.into());
        }
    }
    let guard = Restore { handles };
    let result = call();
    let restored = guard.restore();
    match result {
        Ok(value) => match restored {
            Some(error) => Err(error),
            None => Ok(value),
        },
        Err(error) => Err(error),
    }
}

struct Restore<'a> {
    handles: Vec<(BorrowedFd<'a>, FdFlags)>,
}

impl Restore<'_> {
    fn restore(mut self) -> Option<io::Error> {
        let handles = std::mem::take(&mut self.handles);
        restore(&handles)
    }
}

impl Drop for Restore<'_> {
    fn drop(&mut self) {
        let _ = restore(&self.handles);
    }
}

fn restore(handles: &[(BorrowedFd<'_>, FdFlags)]) -> Option<io::Error> {
    let mut error = None;
    for (fd, flags) in handles.iter().rev() {
        if let Err(errno) = fcntl_setfd(*fd, *flags)
            && error.is_none()
        {
            error = Some(errno.into());
        }
    }
    error
}
