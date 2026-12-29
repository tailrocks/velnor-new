// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs::File;
use std::os::fd::AsRawFd;

use rustix::io::{FdFlags, fcntl_setfd};

use crate::exec::ExecError;
use crate::exec::private::fd_path;
use crate::job_path::PinnedTemp;

pub(super) struct Scratch {
    pub(super) private: Vec<(String, String)>,
    pub(super) handles: Vec<File>,
}

pub(super) fn create(temp: &PinnedTemp, scratch: &[(&str, &str)]) -> Result<Scratch, ExecError> {
    let mut private = Vec::new();
    let mut handles = Vec::new();
    for (variable, name) in scratch {
        let path = temp.control_shown().join(name);
        let handle = temp
            .control_dir()
            .create_replacing(OsStr::new(name))
            .map_err(|source| ExecError::io(format!("write {}", path.display()), source))?;
        fcntl_setfd(&handle, FdFlags::empty()).map_err(|source| {
            ExecError::io(
                format!("let the step inherit {}", path.display()),
                source.into(),
            )
        })?;
        private.push((
            (*variable).to_owned(),
            fd_path(handle.as_raw_fd()).to_string_lossy().into_owned(),
        ));
        handles.push(handle);
    }
    Ok(Scratch { private, handles })
}
