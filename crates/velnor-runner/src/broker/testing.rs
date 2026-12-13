// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::thread::JoinHandle;

use anyhow::{Context, Result};
use rustix::io::{FdFlags, fcntl_setfd};
use rustix::net::{AddressFamily, SocketFlags, SocketType, socketpair};
use tokio::sync::oneshot;

use super::{Broker, TrustedFacts, serve};
use crate::job_message::AgentJobRequestMessage;

#[derive(Debug)]
pub struct TestBroker {
    stop: Option<oneshot::Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

fn run(facts: TrustedFacts, root: PathBuf, near: OwnedFd, stop: oneshot::Receiver<()>) {
    let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    else {
        return;
    };
    runtime.block_on(async move {
        let broker = Broker::new(facts, root);
        tokio::select! {
            _ = serve(near, &broker) => {}
            _ = stop => {}
        }
    });
}

pub fn start(facts_json: &str, store_root: &Path) -> Result<(TestBroker, OwnedFd)> {
    let facts = TrustedFacts::parse(facts_json.as_bytes())?;
    let (near, far) = socketpair(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::empty(),
        None,
    )
    .context("create the broker socket pair")?;
    fcntl_setfd(&near, FdFlags::CLOEXEC).context("close the broker socket to the runner")?;
    fcntl_setfd(&far, FdFlags::empty()).context("let the runner inherit the broker socket")?;
    let root = store_root.to_path_buf();
    let (stop, stopped) = oneshot::channel();
    let thread = std::thread::Builder::new()
        .name("test-broker".to_owned())
        .spawn(move || run(facts, root, near, stopped))
        .context("start the test broker")?;
    Ok((
        TestBroker {
            stop: Some(stop),
            thread: Some(thread),
        },
        far,
    ))
}

pub fn facts_json_of_job(job_json: &str) -> Result<String> {
    let message = AgentJobRequestMessage::parse_json(job_json)?;
    let facts = TrustedFacts::from_job_message(&message)?;
    serde_json::to_string(&facts).context("serialize the trusted facts")
}

impl Drop for TestBroker {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
