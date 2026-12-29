// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[cfg(target_os = "linux")]
use std::os::fd::BorrowedFd;
#[cfg(target_os = "linux")]
use std::path::PathBuf;
use std::process::Stdio;

use rustix::io::{FdFlags, fcntl_getfd, fcntl_setfd};
use tokio::process::{Child, Command};

use super::step::ProcessSpec;
use crate::broker::isolate;

pub(crate) enum ExecSpec<'a> {
    Direct(std::marker::PhantomData<&'a ()>),
    #[cfg(target_os = "linux")]
    Confined {
        command: &'a str,
        arg0: &'a str,
        held: Option<BorrowedFd<'a>>,
        write_dirs: &'a [PathBuf],
    },
}

impl ExecSpec<'_> {
    pub(crate) fn direct() -> Self {
        Self::Direct(std::marker::PhantomData)
    }
}

pub(super) fn spawn(spec: &ProcessSpec<'_>) -> std::io::Result<Child> {
    let mut command = match &spec.exec {
        ExecSpec::Direct(marker) => {
            let _ = marker;
            let mut command = Command::new(spec.program);
            command.args(spec.args);
            command
        }
        #[cfg(target_os = "linux")]
        ExecSpec::Confined {
            command: target,
            arg0,
            held,
            write_dirs,
        } => {
            if let Some(fd) = held {
                rustix::fs::fstat(fd).map_err(std::io::Error::from)?;
            }
            let helper = std::env::current_exe()?;
            let mut command = Command::new(helper);
            command.arg("mise-exec");
            for directory in *write_dirs {
                command.arg("--write").arg(directory);
            }
            command.arg("--arg0").arg(arg0);
            command.arg("--");
            command.arg(target);
            command.args(spec.args);
            command
        }
    };
    command.current_dir(spec.dir).env_clear();
    if spec.isolated {
        isolate(command.as_std_mut());
    }
    command
        .envs(spec.env.iter().map(|(name, value)| (name, value)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let _guard = crate::spawn_lock::guard();
    let mut handles = Vec::with_capacity(spec.inherit.len());
    for file in spec.inherit {
        let flags = fcntl_getfd(*file).map_err(std::io::Error::from)?;
        handles.push((*file, flags));
        if let Err(error) = fcntl_setfd(*file, FdFlags::empty()) {
            let _ = restore(&handles);
            return Err(error.into());
        }
    }
    let child = command.spawn();
    let restored = restore(&handles);
    match (child, restored) {
        (_, Some(error)) => Err(error),
        (child, None) => child,
    }
}

fn restore(handles: &[(&std::fs::File, FdFlags)]) -> Option<std::io::Error> {
    let mut error = None;
    for (file, flags) in handles.iter().rev() {
        if let Err(errno) = fcntl_setfd(*file, *flags)
            && error.is_none()
        {
            error = Some(std::io::Error::from(errno));
        }
    }
    error
}
