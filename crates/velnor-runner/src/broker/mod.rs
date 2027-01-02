// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod access;
mod adopt;
mod budget;
pub(crate) mod cache;
pub(crate) mod facts;
mod git;
mod incoming;
mod layout;
mod live;
mod location;
mod mirror;
mod mismatch;
pub(crate) mod odb;
pub(crate) mod proto;
mod publish;
mod purge_seam;
mod readable;
mod remote;
mod repair;
mod requests;
pub(crate) mod safe_fs;
pub(crate) mod seed;
mod serve;
#[cfg(feature = "test-support")]
pub mod testing;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_abandon;
#[cfg(test)]
mod tests_budget;
#[cfg(test)]
mod tests_commit;
#[cfg(test)]
mod tests_enter;
#[cfg(test)]
mod tests_entry;
#[cfg(test)]
mod tests_events;
#[cfg(test)]
mod tests_gc;
#[cfg(test)]
mod tests_growth;
#[cfg(test)]
mod tests_growth_leases;
#[cfg(test)]
mod tests_live;
#[cfg(test)]
mod tests_owner;
#[cfg(test)]
mod tests_purge;
#[cfg(test)]
mod tests_remote;
#[cfg(test)]
mod tests_repair;
#[cfg(test)]
mod tests_serve;
#[cfg(test)]
mod tests_swap;
#[cfg(test)]
mod tests_upload;
mod tool;
pub(crate) mod tools_index;
mod tools_index_publish;
mod transfer;
mod upload;
mod walk;
mod writer;

use std::future::Future;
use std::io::PipeWriter;
use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, anyhow};

pub(crate) use mirror::Lease;
use mirror::{Repair, RepairPlan};

pub(crate) use adopt::BROKER_FD_ENV;
#[cfg(target_os = "linux")]
pub(crate) use adopt::inherited_descriptor;
pub(crate) use facts::TrustedFacts;
pub(crate) use git::{TREE_PROBE, git_args, isolate};
use layout::Layout;
pub(crate) use location::mirror_path;
pub(crate) use proto::{FailedStep, Request, Response, Token, Window};
pub(crate) use remote::{BrokerClient, RemoteError};
pub(crate) use serve::serve;
use upload::Session;
use writer::Via;
pub(crate) use writer::{CacheUpload, StoreWriter};

const REPAIR_CAP: Duration = Duration::from_mins(10);
const FETCH_CAP: Duration = Duration::from_mins(30);

async fn within<T>(what: &str, cap: Duration, work: impl Future<Output = Result<T>>) -> Result<T> {
    tokio::time::timeout(cap, work)
        .await
        .unwrap_or_else(|_| Err(anyhow!("{what} took longer than {} seconds", cap.as_secs())))
}

pub(crate) struct Reply {
    pub(crate) response: Response,
    pub(crate) pipe: Option<PipeWriter>,
}

impl From<Response> for Reply {
    fn from(response: Response) -> Self {
        Self {
            response,
            pipe: None,
        }
    }
}

pub(super) fn mirrored(result: anyhow::Result<Response>) -> Reply {
    result
        .unwrap_or_else(|error| Response::Failed {
            message: format!("{error:#}"),
        })
        .into()
}

pub(super) fn failed(message: &str) -> Reply {
    Response::Failed {
        message: message.to_owned(),
    }
    .into()
}

pub(crate) enum UploadSlot {
    Cache(Session),
    Tool(tool::ToolSession),
}

pub(crate) struct Broker {
    facts: Box<TrustedFacts>,
    layout: Layout,
    repair_cap: Duration,
    fetch_cap: Duration,
    mirror_limits: mirror::Limits,
    leased: std::sync::Mutex<Option<Lease>>,
    work_dir: std::sync::Mutex<Option<PathBuf>>,
}

impl Broker {
    pub(crate) fn new(facts: TrustedFacts, root: PathBuf) -> Self {
        Self {
            facts: Box::new(facts),
            layout: Layout::new(root),
            repair_cap: REPAIR_CAP,
            fetch_cap: FETCH_CAP,
            mirror_limits: mirror::Limits::default(),
            leased: std::sync::Mutex::new(None),
            work_dir: std::sync::Mutex::new(None),
        }
    }

    pub(crate) fn set_work_dir(&self, path: PathBuf) {
        *self
            .work_dir
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(path);
    }

    fn work_dir(&self) -> Option<PathBuf> {
        self.work_dir
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    #[cfg(test)]
    fn with_repair_cap(mut self, cap: Duration) -> Self {
        self.repair_cap = cap;
        self
    }

    #[cfg(test)]
    fn with_mirror_limits(mut self, limits: mirror::Limits) -> Self {
        self.mirror_limits = limits;
        self
    }

    #[cfg(test)]
    fn with_fetch_cap(mut self, cap: Duration) -> Self {
        self.fetch_cap = cap;
        self
    }

    #[cfg(test)]
    fn with_lock_wait(mut self, wait: std::time::Duration) -> Self {
        self.layout.lock_wait = wait;
        self
    }

    #[cfg(test)]
    fn with_budget(mut self, budget: u64) -> Self {
        self.layout.budget = budget;
        self
    }

    #[cfg(test)]
    fn with_clock(mut self, clock: layout::Clock) -> Self {
        self.layout.clock = clock;
        self
    }

    #[cfg(test)]
    fn with_max_data(mut self, limit: u64) -> Self {
        self.layout.max_data = limit;
        self
    }

    pub(crate) async fn begin_cache(
        &self,
        key: &str,
        version: &str,
    ) -> Result<CacheUpload<'_>, Response> {
        let mut slot: Option<UploadSlot> = None;
        let request = Request::BeginCache {
            key: key.to_owned(),
            version: version.to_owned(),
        };
        match self.handle(&mut slot, request).await {
            Reply {
                response: Response::Ready,
                pipe: Some(writer),
            } => Ok(CacheUpload {
                via: Via::InProcess {
                    broker: self,
                    slot: Box::new(slot),
                },
                writer: Some(writer),
            }),
            Reply { response, .. } => Err(response),
        }
    }

    async fn fetch_mirror(&self, token: Option<&str>, all_refs: bool) -> Reply {
        let fetched = mirror::fetch(
            &self.layout.root,
            &self.facts,
            token,
            self.fetch_cap,
            all_refs,
            self.mirror_limits,
        )
        .await;
        mirrored(fetched.map(|notices| Response::Done { notices }))
    }

    async fn repair_mirror(
        &self,
        token: Option<&str>,
        window: Window,
        failed: FailedStep,
        all_refs: bool,
    ) -> Reply {
        let repaired = mirror::repair(
            &self.layout.root,
            &self.facts,
            token,
            RepairPlan {
                window,
                failed,
                all_refs,
            },
            self.repair_cap,
            self.mirror_limits,
        )
        .await;
        mirrored(repaired.map(|repair| match repair {
            Repair::Sound => Response::Sound,
            Repair::Repaired(notices) => Response::Done { notices },
        }))
    }

    pub(crate) async fn handle(&self, slot: &mut Option<UploadSlot>, request: Request) -> Reply {
        match request {
            Request::FetchMirror { token, all_refs } => {
                self.fetch_mirror(token.as_ref().map(Token::expose), all_refs)
                    .await
            }
            Request::RepairMirror {
                token,
                window,
                failed: step,
                all_refs,
            } => {
                self.repair_mirror(token.as_ref().map(Token::expose), window, step, all_refs)
                    .await
            }
            Request::BeginCache { key, version } => {
                requests::begin_cache_upload(&self.layout, &self.facts, slot, key, version)
            }
            Request::SealCache { bytes } => requests::seal_cache_upload(slot, bytes).await,
            Request::TouchCache {
                scope,
                key,
                version,
            } => requests::touch_cache(&self.layout, &self.facts, &scope, &key, &version),
            Request::AbortCache => requests::abort_cache_upload(slot).await,
            Request::BeginTool { digest, content } => {
                requests::begin_tool_upload(&self.layout, &self.facts, slot, digest, content)
            }
            Request::SealTool { digest: _, bytes } => requests::seal_tool_upload(slot, bytes).await,
            Request::AbortTool => requests::abort_tool_upload(slot).await,
            Request::PublishToolsIndex {
                tools_key,
                store_key,
                activation_digest,
                mise_version,
                bin_dirs,
                env_exports,
                tool_versions,
                mbx_cargo_shim_target,
            } => {
                let record = tools_index::Record {
                    store_key,
                    activation_digest,
                    bin_dirs,
                    env_exports,
                    tool_versions,
                    mbx_cargo_shim_target,
                };
                tools_index_publish::publish(
                    &self.layout,
                    &self.facts,
                    &mise_version,
                    tools_key,
                    record,
                )
                .await
                .into()
            }
            Request::PublishSeed {
                sha,
                sparse,
                path,
                sparse_patterns,
                cone,
            } => seed_reply(self, sha, sparse, path, sparse_patterns, cone).await,
        }
    }
}

async fn seed_reply(
    broker: &Broker,
    sha: String,
    sparse: String,
    path: String,
    sparse_patterns: Vec<String>,
    cone: bool,
) -> Reply {
    requests::publish_seed(
        &broker.layout,
        &broker.facts,
        broker.work_dir(),
        sha,
        sparse,
        path,
        requests::SeedSparse {
            patterns: sparse_patterns,
            cone,
        },
    )
    .await
}

impl Drop for Broker {
    fn drop(&mut self) {
        self.layout.remove_all();
    }
}
