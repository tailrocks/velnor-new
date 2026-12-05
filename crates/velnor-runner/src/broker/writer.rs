// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::PipeWriter;

use super::upload::Session;
use super::{Broker, BrokerClient, RemoteError, Reply, Request, Response, TrustedFacts};

pub(super) enum Via<'a> {
    InProcess {
        broker: &'a Broker,
        slot: Option<Session>,
    },
    Remote(&'a BrokerClient),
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
    pub(crate) fn take_writer(&mut self) -> Option<PipeWriter> {
        self.writer.take()
    }

    async fn finish(self, request: Request) -> Response {
        match self.via {
            Via::InProcess { broker, mut slot } => broker.handle(&mut slot, request).await.response,
            Via::Remote(client) => answered(client.call(request).await),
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
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "only the remote transport tests build it until the sandbox launches jobs through it"
        )
    )]
    Remote(BrokerClient),
    Unavailable(String),
}

impl StoreWriter {
    pub(crate) fn facts(&self) -> Result<&TrustedFacts, String> {
        match self {
            Self::InProcess(broker) => Ok(&broker.facts),
            Self::Remote(client) => Ok(client.facts()),
            Self::Unavailable(reason) => Err(reason.clone()),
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
                        via: Via::Remote(client),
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
