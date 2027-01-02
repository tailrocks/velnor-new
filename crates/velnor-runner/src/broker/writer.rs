// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{PipeWriter, Seek as _, SeekFrom};
use std::path::Path;

use super::{
    Broker, BrokerClient, Lease, RemoteError, Reply, Request, Response, TrustedFacts, UploadSlot,
};

pub(super) enum Via<'a> {
    InProcess {
        broker: &'a Broker,
        slot: Box<Option<UploadSlot>>,
    },
    Remote(Open),
}

pub(super) struct Open {
    client: BrokerClient,
    armed: bool,
}

impl Open {
    pub(super) fn of(client: &BrokerClient) -> Self {
        Self {
            client: client.clone(),
            armed: true,
        }
    }

    fn close(mut self) -> BrokerClient {
        self.armed = false;
        self.client.clone()
    }
}

impl Drop for Open {
    fn drop(&mut self) {
        if self.armed {
            self.client.release_upload();
        }
    }
}

struct ToolOpen {
    client: BrokerClient,
    armed: bool,
}

impl ToolOpen {
    fn of(client: &BrokerClient) -> Self {
        Self {
            client: client.clone(),
            armed: true,
        }
    }

    fn close(mut self) -> BrokerClient {
        self.armed = false;
        self.client.clone()
    }
}

impl Drop for ToolOpen {
    fn drop(&mut self) {
        if self.armed {
            self.client.release_tool_upload();
        }
    }
}

pub(crate) struct CacheUpload<'a> {
    pub(super) via: Via<'a>,
    pub(super) writer: Option<PipeWriter>,
}

fn answered(result: Result<Reply, RemoteError>) -> Response {
    result.map_or_else(
        |error| Response::Failed {
            message: error.to_string(),
        },
        |reply| reply.response,
    )
}

impl CacheUpload<'_> {
    #[cfg(test)]
    pub(super) fn pump_finished(&self) -> bool {
        matches!(&self.via, Via::InProcess { slot, .. } if slot.iter().any(|slot| matches!(slot, UploadSlot::Cache(session) if session.pump_finished())))
    }

    pub(crate) fn take_writer(&mut self) -> Option<PipeWriter> {
        self.writer.take()
    }

    async fn finish(self, request: Request) -> Response {
        match self.via {
            Via::InProcess { broker, mut slot } => broker.handle(&mut slot, request).await.response,
            Via::Remote(open) => answered(open.close().call(request).await),
        }
    }

    pub(crate) async fn seal(self, bytes: u64) -> Response {
        self.finish(Request::SealCache { bytes }).await
    }

    pub(crate) async fn abort(self) -> Response {
        self.finish(Request::AbortCache).await
    }
}

pub(crate) enum StoreWriter {
    InProcess(Box<Broker>),
    Remote(BrokerClient),
    Unavailable(String),
}

impl StoreWriter {
    #[cfg(test)]
    pub(super) fn local(broker: Broker) -> Self {
        Self::InProcess(Box::new(broker))
    }

    pub(crate) fn facts(&self) -> Result<&TrustedFacts, String> {
        match self {
            Self::InProcess(broker) => Ok(&broker.facts),
            Self::Remote(client) => Ok(client.facts()),
            Self::Unavailable(reason) => Err(reason.clone()),
        }
    }

    pub(crate) async fn lease(&self, mirror: &Path) -> anyhow::Result<Option<Lease>> {
        match self {
            Self::InProcess(_) => Ok(Some(Lease::shared(mirror).await?)),
            Self::Remote(_) | Self::Unavailable(_) => Ok(None),
        }
    }

    pub(crate) async fn request(&self, request: Request) -> Response {
        match self {
            Self::InProcess(broker) => broker.handle(&mut None, request).await.response,
            Self::Remote(client) => answered(client.call(request).await),
            Self::Unavailable(reason) => Response::Failed {
                message: reason.clone(),
            },
        }
    }

    pub(crate) async fn begin_cache(
        &self,
        key: &str,
        version: &str,
    ) -> Result<CacheUpload<'_>, Response> {
        match self {
            Self::InProcess(broker) => broker.begin_cache(key, version).await,
            Self::Remote(client) => {
                let request = Request::BeginCache {
                    key: key.to_owned(),
                    version: version.to_owned(),
                };
                match client.call(request).await {
                    Ok(Reply {
                        response: Response::Ready,
                        pipe: Some(writer),
                    }) => Ok(CacheUpload {
                        via: Via::Remote(Open::of(client)),
                        writer: Some(writer),
                    }),
                    other => Err(answered(other)),
                }
            }
            Self::Unavailable(reason) => Err(Response::Failed {
                message: reason.clone(),
            }),
        }
    }

    pub(crate) async fn publish_tool(
        &self,
        digest: &str,
        content: &str,
        source: &std::fs::File,
    ) -> Result<(), String> {
        match self {
            Self::InProcess(broker) => publish_tool_local(broker, digest, content, source).await,
            Self::Remote(client) => publish_tool_remote(client, digest, content, source).await,
            Self::Unavailable(reason) => Err(reason.clone()),
        }
    }

    pub(crate) async fn publish_seed(
        &self,
        sha: &str,
        sparse: &str,
        sparse_patterns: &[String],
        cone: bool,
        workspace: &Path,
    ) -> Result<(), String> {
        match self {
            Self::InProcess(broker) => super::seed::publish(
                &broker.layout.root,
                &broker.facts,
                sha,
                sparse,
                sparse_patterns,
                cone,
                workspace,
            )
            .await
            .map_or_else(
                || Err("the seed could not be published".to_owned()),
                |()| Ok(()),
            ),
            Self::Remote(client) => {
                let path = work_relative(workspace)
                    .ok_or_else(|| "the workspace is outside the job work directory".to_owned())?;
                let request = Request::PublishSeed {
                    sha: sha.to_owned(),
                    sparse: sparse.to_owned(),
                    path,
                    sparse_patterns: sparse_patterns.to_vec(),
                    cone,
                };
                match client.call(request).await {
                    Ok(Reply {
                        response: Response::Done { .. },
                        ..
                    }) => Ok(()),
                    Ok(Reply { response, .. }) => Err(answer_message(response)),
                    Err(error) => Err(error.to_string()),
                }
            }
            Self::Unavailable(reason) => Err(reason.clone()),
        }
    }
}

fn work_relative(workspace: &Path) -> Option<String> {
    let relative = workspace.strip_prefix("/work").ok()?;
    let mut parts = Vec::new();
    for component in relative.components() {
        match component {
            std::path::Component::Normal(part) => parts.push(part.to_str()?.to_owned()),
            std::path::Component::CurDir => {}
            _ => return None,
        }
    }
    Some(parts.join("/"))
}

fn answer_message(response: Response) -> String {
    match response {
        Response::Failed { message } => message,
        Response::Denied(reason) => format!("denied: {reason}"),
        other => format!("unexpected broker answer: {other:?}"),
    }
}

async fn feed_tool(source: &std::fs::File, writer: PipeWriter) -> Result<u64, String> {
    let mut input = source.try_clone().map_err(|error| error.to_string())?;
    tokio::task::spawn_blocking(move || {
        input
            .seek(SeekFrom::Start(0))
            .map_err(|error| error.to_string())?;
        let mut output = writer;
        std::io::copy(&mut input, &mut output).map_err(|error| error.to_string())
    })
    .await
    .map_err(|error| format!("the tool upload task failed: {error}"))?
}

async fn publish_tool_local(
    broker: &Broker,
    digest: &str,
    content: &str,
    source: &std::fs::File,
) -> Result<(), String> {
    let mut slot = None;
    let request = Request::BeginTool {
        digest: digest.to_owned(),
        content: content.to_owned(),
    };
    let writer = match broker.handle(&mut slot, request).await {
        Reply {
            response: Response::AlreadyExists,
            ..
        } => return Ok(()),
        Reply {
            response: Response::Ready,
            pipe: Some(writer),
        } => writer,
        Reply { response, .. } => return Err(answer_message(response)),
    };
    let bytes = match feed_tool(source, writer).await {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = broker.handle(&mut slot, Request::AbortTool).await;
            return Err(error);
        }
    };
    let request = Request::SealTool {
        digest: digest.to_owned(),
        bytes,
    };
    match broker.handle(&mut slot, request).await.response {
        Response::Published { .. } | Response::AlreadyExists => Ok(()),
        response => Err(answer_message(response)),
    }
}

async fn publish_tool_remote(
    client: &BrokerClient,
    digest: &str,
    content: &str,
    source: &std::fs::File,
) -> Result<(), String> {
    let request = Request::BeginTool {
        digest: digest.to_owned(),
        content: content.to_owned(),
    };
    let mut reply = client
        .call(request)
        .await
        .map_err(|error| error.to_string())?;
    match reply.response {
        Response::AlreadyExists => return Ok(()),
        Response::Ready => {}
        response => return Err(answer_message(response)),
    }
    let open = ToolOpen::of(client);
    let writer = reply
        .pipe
        .take()
        .ok_or_else(|| "the tool pipe is missing".to_owned())?;
    let bytes = match feed_tool(source, writer).await {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = open.close().call(Request::AbortTool).await;
            return Err(error);
        }
    };
    let request = Request::SealTool {
        digest: digest.to_owned(),
        bytes,
    };
    match open.close().call(request).await {
        Ok(reply) => match reply.response {
            Response::Published { .. } | Response::AlreadyExists => Ok(()),
            response => Err(answer_message(response)),
        },
        Err(error) => Err(error.to_string()),
    }
}
