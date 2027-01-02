// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use super::access;
use super::facts::TrustedFacts;
use super::layout::Layout;
use super::proto::{Denied, Response};
use super::seed;
use super::tool;
use super::upload;
use super::{Reply, UploadSlot, failed, mirrored};

pub(super) fn begin_cache_upload(
    layout: &Layout,
    facts: &TrustedFacts,
    slot: &mut Option<UploadSlot>,
    key: String,
    version: String,
) -> Reply {
    if slot.is_some() {
        return failed("a cache upload is already open on this connection");
    }
    match upload::begin(layout, facts, key, version) {
        Ok((session, pipe)) => {
            *slot = Some(UploadSlot::Cache(session));
            Reply {
                response: Response::Ready,
                pipe: Some(pipe),
            }
        }
        Err(response) => response.into(),
    }
}

pub(super) async fn seal_cache_upload(slot: &mut Option<UploadSlot>, bytes: u64) -> Reply {
    match slot.take() {
        Some(UploadSlot::Cache(session)) => session.seal(bytes).await.into(),
        Some(other) => {
            *slot = Some(other);
            failed("a cache upload is not open on this connection")
        }
        None => failed("no cache upload is open on this connection"),
    }
}

pub(super) fn touch_cache(
    layout: &Layout,
    facts: &TrustedFacts,
    scope: &str,
    key: &str,
    version: &str,
) -> Reply {
    mirrored(
        access::touch(layout, facts, scope, key, version).map(|()| Response::Done {
            notices: Vec::new(),
        }),
    )
}

pub(super) async fn abort_cache_upload(slot: &mut Option<UploadSlot>) -> Reply {
    match slot.take() {
        Some(UploadSlot::Cache(session)) => session.abort().await.into(),
        Some(other) => {
            *slot = Some(other);
            failed("a cache upload is not open on this connection")
        }
        None => Response::Done {
            notices: Vec::new(),
        }
        .into(),
    }
}

pub(super) fn begin_tool_upload(
    layout: &Layout,
    facts: &TrustedFacts,
    slot: &mut Option<UploadSlot>,
    digest: String,
    content: String,
) -> Reply {
    if facts.is_fork_pull_request() {
        return Response::Denied(Denied::ForkPullRequest).into();
    }
    if !facts.may_publish_shared_tools() {
        return Response::Denied(Denied::ReadOnlyEvent).into();
    }
    if slot.is_some() {
        return failed("an upload is already open on this connection");
    }
    match tool::begin(layout, digest, content) {
        Ok((session, pipe)) => {
            *slot = Some(UploadSlot::Tool(session));
            Reply {
                response: Response::Ready,
                pipe: Some(pipe),
            }
        }
        Err(response) => response.into(),
    }
}

pub(super) async fn seal_tool_upload(slot: &mut Option<UploadSlot>, bytes: u64) -> Reply {
    match slot.take() {
        Some(UploadSlot::Tool(session)) => session.seal(bytes).await.into(),
        Some(other) => {
            *slot = Some(other);
            failed("a tool upload is not open on this connection")
        }
        None => failed("no tool upload is open on this connection"),
    }
}

pub(super) async fn abort_tool_upload(slot: &mut Option<UploadSlot>) -> Reply {
    match slot.take() {
        Some(UploadSlot::Tool(session)) => session.abort().await.into(),
        Some(other) => {
            *slot = Some(other);
            failed("a tool upload is not open on this connection")
        }
        None => Response::Done {
            notices: Vec::new(),
        }
        .into(),
    }
}

pub(super) struct SeedSparse {
    pub(super) patterns: Vec<String>,
    pub(super) cone: bool,
}

pub(super) async fn publish_seed(
    layout: &Layout,
    facts: &TrustedFacts,
    work_dir: Option<PathBuf>,
    sha: String,
    sparse: String,
    path: String,
    sparse_mode: SeedSparse,
) -> Reply {
    if facts.is_fork_pull_request() {
        return Response::Denied(Denied::ForkPullRequest).into();
    }
    if !facts.may_write_stores() {
        return Response::Denied(Denied::ReadOnlyEvent).into();
    }
    if !seed::valid_sha(&sha) || !seed::valid_sparse(&sparse) {
        return failed("the seed key is not a commit and sparse digest");
    }
    let Some(work_dir) = work_dir else {
        return failed("the store broker has no job work directory");
    };
    let Some(relative) = seed::relative_path(&path) else {
        return failed("the seed source path is not relative to the job work directory");
    };
    let Ok(root) = std::fs::canonicalize(&work_dir) else {
        return failed("the job work directory is not available");
    };
    let Ok(source) = std::fs::canonicalize(root.join(relative)) else {
        return failed("the seed source does not exist in the job work directory");
    };
    if !source.starts_with(&root) {
        return failed("the seed source is outside the job work directory");
    }
    if !source.is_dir() {
        return failed("the seed source is not a directory");
    }
    let head_path = source.join(".git/HEAD");
    if !std::fs::symlink_metadata(&head_path)
        .is_ok_and(|meta| meta.is_file() && !meta.file_type().is_symlink())
    {
        return failed("the seed source is not a checkout of the commit");
    }
    let Ok(head) = std::fs::read_to_string(&head_path) else {
        return failed("the seed source is not a checkout of the commit");
    };
    if head.trim() != sha {
        return failed("the seed source is not a checkout of the commit");
    }
    if seed::publish(
        &layout.root,
        facts,
        &sha,
        &sparse,
        &sparse_mode.patterns,
        sparse_mode.cone,
        &source,
    )
    .await
    .is_none()
    {
        return failed("the seed could not be published");
    }
    Response::Done {
        notices: Vec::new(),
    }
    .into()
}
