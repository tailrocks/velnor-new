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

pub const TOOLS_INDEX_DIR: &str = super::tools_index::INDEX_DIR;

#[must_use]
pub fn derive_tools_key(store_key: &str, activation_digest: &str) -> String {
    super::tools_index::derive_tools_key(store_key, activation_digest)
}

pub fn cache_owner_hash(server_url: &str, repository_id: u64) -> Result<String> {
    let facts = serde_json::json!({
        "repository_id": repository_id,
        "repository": "tailrocks/velnor-new",
        "server_url": server_url,
        "default_branch": "main",
        "sha": "0123456789abcdef0123456789abcdef01234567",
        "run_id": 1,
        "run_attempt": 1,
        "event_name": "push",
        "event": {"kind": "branch", "branch": "main"},
    });
    let parsed = TrustedFacts::parse(serde_json::to_vec(&facts)?.as_slice())?;
    Ok(super::cache::owner_hash(&super::cache::CacheOwner::of(
        &parsed,
    )))
}

#[must_use]
pub fn tools_identity(
    mise_version: &str,
    config: &str,
    lock: Option<&str>,
    rust_toolchain: Option<&str>,
) -> (String, String) {
    crate::native::test_tools_identity(mise_version, config, lock, rust_toolchain)
}

pub fn tools_index_bytes(
    store_key: &str,
    activation_digest: &str,
    bin_dirs: &[String],
    env_exports: &[(String, String)],
    tool_versions: &[(String, String)],
    mbx_cargo_shim_target: Option<&str>,
) -> Result<(Vec<u8>, String)> {
    let record = super::tools_index::Record {
        store_key: store_key.to_owned(),
        activation_digest: activation_digest.to_owned(),
        bin_dirs: bin_dirs.to_vec(),
        env_exports: env_exports.to_vec(),
        tool_versions: tool_versions.to_vec(),
        mbx_cargo_shim_target: mbx_cargo_shim_target.map(str::to_owned),
    };
    let bytes = record
        .encode()
        .context("the tools index entries exceed their limits")?;
    let digest = super::tools_index::digest_hex(&bytes)
        .context("the tools index digest could not be computed")?;
    Ok((bytes, digest))
}

impl Drop for TestBroker {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}
