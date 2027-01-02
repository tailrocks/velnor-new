// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, IoSliceMut, PipeWriter};
use std::mem::MaybeUninit;
use std::os::fd::OwnedFd;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

use rustix::cmsg_space;
use rustix::io::{FdFlags, fcntl_setfd};
use rustix::net::{
    RecvAncillaryBuffer, RecvAncillaryMessage, RecvFlags, ReturnFlags, Shutdown, recvmsg, shutdown,
};
use tokio::io::{AsyncWriteExt, Interest};
use tokio::net::UnixStream;
use tokio::sync::{Mutex, oneshot};

use super::Reply;
use super::facts::TrustedFacts;
use super::proto::{FrameError, MAX_FRAME, Request, Response, decode, encode};
use super::serve::stream;

#[cfg(not(target_vendor = "apple"))]
const RECEIVE: RecvFlags = RecvFlags::CMSG_CLOEXEC;
#[cfg(target_vendor = "apple")]
const RECEIVE: RecvFlags = RecvFlags::empty();

#[derive(Debug, thiserror::Error)]
pub(crate) enum RemoteError {
    #[error(transparent)]
    Frame(#[from] FrameError),
    #[error("the store broker connection failed: {0}")]
    Io(#[from] io::Error),
    #[error("the store broker closed the connection")]
    Closed,
    #[error("the store broker did not start with its trusted facts")]
    NoHello,
    #[error("the store broker sent an unexpected {0}")]
    Unexpected(&'static str),
}

const STALE_NONE: u8 = 0;
const STALE_CACHE: u8 = 1;
const STALE_TOOL: u8 = 2;

struct Shared {
    facts: TrustedFacts,
    link: Mutex<UnixStream>,
    stale: AtomicU8,
}

#[derive(Clone)]
pub(crate) struct BrokerClient {
    shared: Arc<Shared>,
}

pub(super) async fn receive(
    stream: &UnixStream,
    buffer: &mut [u8],
) -> io::Result<(usize, Vec<OwnedFd>)> {
    stream
        .async_io(Interest::READABLE, || {
            let mut space = [MaybeUninit::uninit(); cmsg_space!(ScmRights(1))];
            let mut control = RecvAncillaryBuffer::new(&mut space);
            let got = recvmsg(
                stream,
                &mut [IoSliceMut::new(&mut *buffer)],
                &mut control,
                RECEIVE,
            )?;
            let mut descriptors = Vec::new();
            for message in control.drain() {
                if let RecvAncillaryMessage::ScmRights(received) = message {
                    for descriptor in received {
                        fcntl_setfd(&descriptor, FdFlags::CLOEXEC)?;
                        descriptors.push(descriptor);
                    }
                }
            }
            if got.flags.contains(ReturnFlags::CTRUNC) {
                return Err(io::Error::other("the descriptor message was truncated"));
            }
            Ok((got.bytes, descriptors))
        })
        .await
}

pub(super) async fn fill(
    stream: &UnixStream,
    buffer: &mut [u8],
    descriptors: &mut Vec<OwnedFd>,
    allowed: usize,
) -> Result<(), RemoteError> {
    let mut filled = 0;
    while filled < buffer.len() {
        let (count, mut received) = receive(stream, &mut buffer[filled..]).await?;
        if count == 0 {
            return Err(RemoteError::Closed);
        }
        if descriptors.len() + received.len() > allowed {
            return Err(RemoteError::Unexpected("descriptor"));
        }
        descriptors.append(&mut received);
        filled += count;
    }
    Ok(())
}

pub(super) async fn read_reply(
    stream: &UnixStream,
) -> Result<(Response, Vec<OwnedFd>), RemoteError> {
    let mut descriptors = Vec::new();
    let mut prefix = [0_u8; 4];
    fill(stream, &mut prefix, &mut descriptors, 1).await?;
    let length = usize::try_from(u32::from_be_bytes(prefix)).unwrap_or(usize::MAX);
    if !(1..=MAX_FRAME).contains(&length) {
        return Err(FrameError::Size.into());
    }
    let mut body = vec![0_u8; length];
    fill(stream, &mut body, &mut descriptors, 1).await?;
    Ok((decode(&body)?, descriptors))
}

async fn transact(
    stream: &mut UnixStream,
    frame: &[u8],
    begins: bool,
) -> Result<Reply, RemoteError> {
    stream.write_all(frame).await?;
    let (response, mut descriptors) = read_reply(stream).await?;
    let pipe = match (
        begins && matches!(response, Response::Ready),
        descriptors.len(),
    ) {
        (true, 1) => descriptors.pop().map(PipeWriter::from),
        (false, 0) => None,
        _ => return Err(RemoteError::Unexpected("descriptor")),
    };
    Ok(Reply { response, pipe })
}

async fn exchange(
    stream: &mut UnixStream,
    frame: &[u8],
    begins: bool,
) -> Result<Reply, RemoteError> {
    let reply = transact(stream, frame, begins).await;
    if reply.is_err() {
        let _ = shutdown(stream, Shutdown::Both);
    }
    reply
}

async fn abort(stream: &mut UnixStream, request: Request) {
    if let Ok(frame) = encode(&request) {
        let _ = exchange(stream, &frame, false).await;
    }
}

async fn settle(shared: &Shared, stream: &mut UnixStream) {
    match shared.stale.swap(STALE_NONE, Ordering::AcqRel) {
        STALE_NONE => {}
        STALE_TOOL => abort(stream, Request::AbortTool).await,
        _ => abort(stream, Request::AbortCache).await,
    }
}

impl BrokerClient {
    pub(crate) async fn connect(socket: OwnedFd) -> Result<Self, RemoteError> {
        let stream = stream(socket)?;
        match read_reply(&stream).await? {
            (Response::Hello(facts), descriptors) if descriptors.is_empty() => Ok(Self {
                shared: Arc::new(Shared {
                    facts: *facts,
                    link: Mutex::new(stream),
                    stale: AtomicU8::new(STALE_NONE),
                }),
            }),
            _ => Err(RemoteError::NoHello),
        }
    }

    pub(crate) fn facts(&self) -> &TrustedFacts {
        &self.shared.facts
    }

    fn mark_stale(&self, kind: u8) {
        self.shared.stale.store(kind, Ordering::Release);
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let shared = self.shared.clone();
            runtime.spawn(async move {
                let mut stream = shared.link.lock().await;
                settle(&shared, &mut stream).await;
            });
        }
    }

    pub(super) fn release_upload(&self) {
        self.mark_stale(STALE_CACHE);
    }

    pub(super) fn release_tool_upload(&self) {
        self.mark_stale(STALE_TOOL);
    }

    pub(crate) async fn call(&self, request: Request) -> Result<Reply, RemoteError> {
        let frame = encode(&request)?;
        let begins = matches!(
            request,
            Request::BeginCache { .. } | Request::BeginTool { .. }
        );
        let seals = matches!(
            request,
            Request::SealCache { .. } | Request::SealTool { .. }
        );
        let abort_request = if matches!(request, Request::BeginTool { .. }) {
            Request::AbortTool
        } else {
            Request::AbortCache
        };
        let shared = self.shared.clone();
        let (mut answer, answered) = oneshot::channel();
        tokio::spawn(async move {
            let mut stream = shared.link.lock().await;
            settle(&shared, &mut stream).await;
            let reply = if seals {
                tokio::select! {
                    reply = exchange(&mut stream, &frame, begins) => reply,
                    () = answer.closed() => {
                        let _ = shutdown(&*stream, Shutdown::Both);
                        Err(RemoteError::Closed)
                    }
                }
            } else {
                exchange(&mut stream, &frame, begins).await
            };
            let holds_upload = matches!(&reply, Ok(Reply { pipe: Some(_), .. }));
            let (received, received_rx) = oneshot::channel::<()>();
            let delivered = answer.send((reply, received)).is_ok();
            if holds_upload && !(delivered && received_rx.await.is_ok()) {
                abort(&mut stream, abort_request).await;
            }
        });
        let (reply, received) = answered.await.map_err(|_| RemoteError::Closed)?;
        let _ = received.send(());
        reply
    }
}
