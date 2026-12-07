// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{self, IoSlice, PipeWriter};
use std::mem::MaybeUninit;
use std::os::fd::{AsFd as _, OwnedFd};
use std::time::Duration;

use rustix::cmsg_space;
use rustix::net::{SendAncillaryBuffer, SendAncillaryMessage, SendFlags, sendmsg};
use tokio::io::{AsyncWriteExt, Interest};
use tokio::net::UnixStream;

use super::proto::{MAX_FRAME, Request, Response, decode, encode};
use super::remote::fill;
use super::upload::Session;
use super::{Broker, Lease, RemoteError, Reply, failed};

const EMPTY_OR_LARGE: &str = "the request is empty or larger than 65536 bytes";
const LARGE_REPLY: &str = "the broker reply was larger than 65536 bytes";
const NOT_A_REQUEST: &str = "the frame is not a valid broker request";
const TRICKLE: &str = "a request frame did not arrive in time";
const SEAL_TOO_SLOW: &str = "the cache seal did not finish in time";

#[derive(Clone, Copy)]
pub(crate) struct Limits {
    pub(crate) read: Duration,
    pub(crate) seal: Duration,
}

impl Limits {
    pub(crate) const JOB: Self = Self {
        read: Duration::from_secs(30),
        seal: Duration::from_mins(10),
    };
}

enum Incoming {
    Body(Vec<u8>),
    Closed,
    Refused,
}

pub(super) fn stream(socket: OwnedFd) -> io::Result<UnixStream> {
    let socket = std::os::unix::net::UnixStream::from(socket);
    socket.set_nonblocking(true)?;
    UnixStream::from_std(socket)
}

fn ended(error: RemoteError) -> io::Result<Incoming> {
    match error {
        RemoteError::Closed => Ok(Incoming::Closed),
        RemoteError::Io(error) => Err(error),
        other => Err(io::Error::other(other)),
    }
}

async fn read_frame(stream: &UnixStream, limit: Duration) -> io::Result<Incoming> {
    stream.readable().await?;
    tokio::time::timeout(limit, whole_frame(stream))
        .await
        .unwrap_or_else(|_| Err(io::Error::new(io::ErrorKind::TimedOut, TRICKLE)))
}

async fn whole_frame(stream: &UnixStream) -> io::Result<Incoming> {
    let mut none = Vec::new();
    let mut prefix = [0_u8; 4];
    if let Err(error) = fill(stream, &mut prefix, &mut none, 0).await {
        return ended(error);
    }
    let length = usize::try_from(u32::from_be_bytes(prefix)).unwrap_or(usize::MAX);
    if !(1..=MAX_FRAME).contains(&length) {
        return Ok(Incoming::Refused);
    }
    let mut body = vec![0_u8; length];
    match fill(stream, &mut body, &mut none, 0).await {
        Ok(()) => Ok(Incoming::Body(body)),
        Err(error) => ended(error),
    }
}

async fn gone(stream: &UnixStream) {
    let mut byte = [0_u8; 1];
    loop {
        if stream.readable().await.is_err() {
            return;
        }
        match stream.try_read(&mut byte) {
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => {}
            _ => return,
        }
    }
}

fn frame_of(response: &Response) -> io::Result<Vec<u8>> {
    encode(response).map_err(io::Error::other)
}

pub(super) fn pass(stream: &UnixStream, frame: &[u8], pipe: &PipeWriter) -> io::Result<usize> {
    let descriptors = [pipe.as_fd()];
    let mut space = [MaybeUninit::uninit(); cmsg_space!(ScmRights(1))];
    let mut control = SendAncillaryBuffer::new(&mut space);
    if !control.push(SendAncillaryMessage::ScmRights(&descriptors)) {
        return Err(io::Error::other("no room for the pipe descriptor"));
    }
    Ok(sendmsg(
        stream,
        &[IoSlice::new(frame)],
        &mut control,
        SendFlags::empty(),
    )?)
}

async fn send(stream: &mut UnixStream, reply: Reply) -> io::Result<()> {
    let Reply { response, pipe } = reply;
    let (frame, pipe) = match encode(&response) {
        Ok(frame) => (frame, pipe),
        Err(_) => (frame_of(&failed(LARGE_REPLY).response)?, None),
    };
    let mut sent = 0;
    if let Some(pipe) = pipe {
        sent = stream
            .async_io(Interest::WRITABLE, || pass(stream, &frame, &pipe))
            .await?;
    }
    stream.write_all(&frame[sent..]).await
}

pub(crate) async fn serve(socket: OwnedFd, broker: &Broker) -> io::Result<()> {
    serve_with(socket, broker, Limits::JOB).await
}

struct Held {
    slot: Option<Session>,
    mirror: Option<Lease>,
}

async fn answer(
    broker: &Broker,
    held: &mut Held,
    request: Request,
    limits: Limits,
) -> Option<Reply> {
    if matches!(request, Request::SealCache { .. }) {
        return tokio::time::timeout(limits.seal, broker.handle(&mut held.slot, request))
            .await
            .ok();
    }
    let mirrored = matches!(
        request,
        Request::FetchMirror { .. } | Request::RepairMirror { .. }
    );
    let reply = broker.handle(&mut held.slot, request).await;
    let usable = matches!(reply.response, Response::Done { .. } | Response::Sound);
    if mirrored
        && usable
        && let Err(error) = broker.lease_mirror(&mut held.mirror).await
    {
        return Some(failed(&format!("{error:#}")));
    }
    Some(reply)
}

pub(super) async fn serve_with(socket: OwnedFd, broker: &Broker, limits: Limits) -> io::Result<()> {
    let mut stream = stream(socket)?;
    send(&mut stream, Response::Hello(broker.facts.clone()).into()).await?;
    let mut held = Held {
        slot: None,
        mirror: None,
    };
    loop {
        let reply = match read_frame(&stream, limits.read).await? {
            Incoming::Closed => return Ok(()),
            Incoming::Refused => {
                send(&mut stream, failed(EMPTY_OR_LARGE)).await?;
                return Ok(());
            }
            Incoming::Body(body) => match decode::<Request>(&body) {
                Ok(request) => tokio::select! {
                    reply = answer(broker, &mut held, request, limits) => {
                        let Some(reply) = reply else {
                            send(&mut stream, failed(SEAL_TOO_SLOW)).await?;
                            return Ok(());
                        };
                        reply
                    },
                    () = gone(&stream) => return Ok(()),
                },
                Err(_) => failed(NOT_A_REQUEST),
            },
        };
        send(&mut stream, reply).await?;
    }
}
