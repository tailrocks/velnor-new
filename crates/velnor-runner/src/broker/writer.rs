// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::PipeWriter;
use std::path::Path;

use super::upload::Session;
use super::{Broker, BrokerClient, Lease, RemoteError, Reply, Request, Response, TrustedFacts};

pub(super) enum Via<'a> {
    InProcess {
        broker: &'a Broker,
        slot: Box<Option<Session>>,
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
        matches!(&self.via, Via::InProcess { slot, .. } if slot.iter().any(Session::pump_finished))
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
    InProcess(Broker),
    Remote(BrokerClient),
    Unavailable(String),
}

impl StoreWriter {
    #[cfg(test)]
    pub(super) fn local(broker: Broker) -> Self {
        Self::InProcess(broker)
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
}
