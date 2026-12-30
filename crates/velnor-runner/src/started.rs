// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, OpenOptions};
use std::io::{PipeWriter, Read, Write};
#[cfg(target_os = "linux")]
use std::os::unix::fs::fchown;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, channel};
use std::time::Duration;

use anyhow::{Context, Result};
#[cfg(target_os = "linux")]
use rustix::fs::{Mode, fchmod};
use rustix::io::{FdFlags, fcntl_setfd};

pub const FD_ENV: &str = "VELNOR_SANDBOX_STARTED_FD";
const BYTE: u8 = b'1';
const LOWEST_FD: i32 = 3;
const SETTLE: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Default)]
pub struct Started(Option<Arc<File>>);

impl Started {
    #[must_use]
    pub const fn none() -> Self {
        Self(None)
    }

    #[must_use]
    pub fn to(file: File) -> Self {
        Self(Some(Arc::new(file)))
    }

    #[must_use]
    pub fn from_environment() -> Self {
        if std::env::var_os(FD_ENV).is_none() {
            return Self::none();
        }
        let opened = inherited_descriptor().and_then(|descriptor| {
            let reopened = OpenOptions::new()
                .write(true)
                .open(format!("/proc/self/fd/{descriptor}"))
                .ok();
            let _ = nix::unistd::close(descriptor);
            reopened
        });
        if opened.is_none() {
            eprintln!("velnor-runner: {FD_ENV} does not name a descriptor that can be written");
        }
        Self(opened.map(Arc::new))
    }

    pub fn announce(&self) {
        if let Some(file) = &self.0 {
            let _ = (&**file).write_all(&[BYTE]);
        }
    }
}

pub(crate) fn inherited_descriptor() -> Option<i32> {
    std::env::var(FD_ENV)
        .ok()?
        .parse::<i32>()
        .ok()
        .filter(|descriptor| *descriptor >= LOWEST_FD)
}

pub(crate) struct Watch(Receiver<bool>);

#[cfg(target_os = "linux")]
fn hand_over(writer: &PipeWriter, uid: u32, gid: u32) -> Result<()> {
    fchown(writer, Some(uid), Some(gid)).context("hand the started pipe to the job user")?;
    fchmod(writer, Mode::WUSR).context("close the started pipe to everyone else")
}

pub(crate) fn pipe(uid: u32, gid: u32) -> Result<(PipeWriter, Watch)> {
    let (mut reader, writer) = std::io::pipe().context("create the started pipe")?;
    #[cfg(target_os = "linux")]
    hand_over(&writer, uid, gid)?;
    #[cfg(not(target_os = "linux"))]
    let _ = (uid, gid);
    fcntl_setfd(&writer, FdFlags::CLOEXEC).context("close the started pipe to other children")?;
    let (sender, receiver) = channel();
    std::thread::Builder::new()
        .name("started-watch".to_owned())
        .spawn(move || {
            let mut byte = [0_u8; 1];
            let seen = reader.read_exact(&mut byte).is_ok() && byte[0] == BYTE;
            let _ = sender.send(seen);
        })
        .context("watch the started pipe")?;
    Ok((writer, Watch(receiver)))
}

impl Watch {
    pub(crate) fn seen(self) -> bool {
        self.0.recv_timeout(SETTLE).unwrap_or(false)
    }
}

#[cfg(test)]
mod tests;
