// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::os::fd::OwnedFd;
use std::time::Duration;

use anyhow::{Context, Result};
use rustix::fs::{FileType, fstat};
use rustix::io::{FdFlags, fcntl_setfd};

use super::BrokerClient;

pub(crate) const BROKER_FD_ENV: &str = "VELNOR_BROKER_FD";
const LOWEST_FD: i32 = 3;
const HELLO_WITHIN: Duration = Duration::from_secs(30);
const NOT_THE_BROKER: &str = "velnor-runner run needs velnor-runner sandbox: VELNOR_BROKER_FD does not name the store broker socket";

pub(crate) fn inherited_descriptor() -> Option<i32> {
    std::env::var(BROKER_FD_ENV)
        .ok()?
        .parse::<i32>()
        .ok()
        .filter(|descriptor| *descriptor >= LOWEST_FD)
}

#[cfg(target_os = "linux")]
fn duplicate(descriptor: i32) -> io::Result<OwnedFd> {
    use rustix::process::{PidfdFlags, PidfdGetfdFlags, getpid, pidfd_getfd, pidfd_open};

    let own = pidfd_open(getpid(), PidfdFlags::empty())?;
    Ok(pidfd_getfd(&own, descriptor, PidfdGetfdFlags::empty())?)
}

#[cfg(not(target_os = "linux"))]
fn duplicate(descriptor: i32) -> io::Result<OwnedFd> {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(format!("/dev/fd/{descriptor}"))
        .map(OwnedFd::from)
}

fn take(descriptor: i32) -> io::Result<OwnedFd> {
    let socket = duplicate(descriptor)?;
    if FileType::from_raw_mode(fstat(&socket)?.st_mode) != FileType::Socket {
        return Err(io::Error::other("the descriptor is not a socket"));
    }
    fcntl_setfd(&socket, FdFlags::CLOEXEC)?;
    nix::unistd::close(descriptor).map_err(io::Error::from)?;
    Ok(socket)
}

impl BrokerClient {
    pub(crate) async fn adopt() -> Result<Self> {
        let descriptor = inherited_descriptor().context(NOT_THE_BROKER)?;
        let socket = take(descriptor)
            .map_err(anyhow::Error::from)
            .context(NOT_THE_BROKER)?;
        tokio::time::timeout(HELLO_WITHIN, Self::connect(socket))
            .await
            .map_err(|_| anyhow::anyhow!("the store broker sent no hello in time"))?
            .map_err(anyhow::Error::from)
            .context(NOT_THE_BROKER)
    }
}
