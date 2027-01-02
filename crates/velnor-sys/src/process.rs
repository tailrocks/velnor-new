// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::io;
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::PathBuf;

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
