// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::future::{Future, ready};
use std::io::{PipeReader, Read as _, Write as _};
use std::os::fd::OwnedFd;
use std::time::Duration;

use anyhow::{Context, Result, anyhow, bail};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::{FdFlags, fcntl_getfd, fcntl_setfd};
use rustix::net::{AddressFamily, SocketFlags, SocketType, socketpair};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, Interest};
use tokio::task::JoinHandle;

use self::upstream::{Upstream, absent, refs};
use super::proto::{Request, Response, decode, encode};
use super::serve::{pass, stream};
use super::tests::{BRANCH, Fixture, TAR, facts_of, version, write_all};
use super::{
    Broker, BrokerClient, CacheUpload, RemoteError, StoreWriter, TrustedFacts, mirror_path, serve,
};

mod abandon;
mod oversize;
mod publish;
mod readable;
mod seed;
mod upstream;

pub(super) type Server = JoinHandle<std::io::Result<()>>;

pub(super) struct Side {
    pub(super) fixture: Fixture,
    pub(super) store: StoreWriter,
}

pub(super) async fn bounded<T>(what: &str, work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), work)
        .await
        .expect(what)
}

pub(super) fn pair() -> Result<(OwnedFd, OwnedFd)> {
    let (near, far) = socketpair(
        AddressFamily::UNIX,
        SocketType::STREAM,
        SocketFlags::empty(),
        None,
    )?;
    fcntl_setfd(&near, FdFlags::CLOEXEC)?;
    fcntl_setfd(&far, FdFlags::CLOEXEC)?;
    Ok((near, far))
}

pub(super) fn serving(fixture: &Fixture) -> Result<(OwnedFd, Server)> {
    let (near, far) = pair()?;
    let broker = fixture.broker.clone();
    Ok((far, tokio::spawn(async move { serve(near, &broker).await })))
}

impl Side {
    fn local(facts: TrustedFacts) -> Result<Self> {
        let fixture = Fixture::from_facts(facts, |broker| broker)?;
        let store = StoreWriter::local(Broker::new(fixture.facts.clone(), fixture.root()));
        Ok(Self { fixture, store })
    }

    pub(super) async fn remote(facts: TrustedFacts) -> Result<Self> {
        let fixture = Fixture::from_facts(facts, |broker| broker)?;
        let (socket, _server) = serving(&fixture)?;
        let client = bounded("the broker hello", BrokerClient::connect(socket)).await?;
        Ok(Self {
            fixture,
            store: StoreWriter::Remote(client),
        })
    }

    pub(super) fn shown(&self, response: &Response) -> String {
        format!("{response:?}").replace(&self.fixture.root().display().to_string(), "<store>")
    }
}

pub(super) async fn sides(facts: TrustedFacts) -> Result<(Side, Side)> {
    Ok((Side::local(facts.clone())?, Side::remote(facts).await?))
}

pub(super) async fn begin_on<'a>(store: &'a StoreWriter, key: &str) -> Result<CacheUpload<'a>> {
    store
        .begin_cache(key, &version())
        .await
        .map_err(|response| anyhow!("{response:?}"))
}

pub(super) async fn put(store: &StoreWriter, key: &str, bytes: &[u8]) -> Response {
    let mut upload = match store.begin_cache(key, &version()).await {
        Ok(upload) => upload,
        Err(response) => return response,
    };
    match write_all(&mut upload, bytes.to_vec()).await {
        Ok(count) => upload.seal(count).await,
        Err(error) => Response::Failed {
            message: format!("{error:#}"),
        },
    }
}

pub(super) async fn touch(store: &StoreWriter, key: &str) -> Response {
    store
        .request(Request::TouchCache {
            scope: "refs/heads/main".to_owned(),
            key: key.to_owned(),
            version: version(),
        })
        .await
}

pub(super) fn done() -> Response {
    Response::Done {
        notices: Vec::new(),
    }
}

pub(super) async fn closed(reader: &PipeReader) -> Result<bool> {
    let reader = reader.try_clone()?;
    tokio::task::spawn_blocking(move || {
        let mut fds = [PollFd::new(&reader, PollFlags::IN)];
        let wait = Timespec {
            tv_sec: 10,
            tv_nsec: 0,
        };
        if poll(&mut fds, Some(&wait))? == 0 {
            return Ok(false);
        }
        let mut byte = [0_u8; 1];
        Ok((&reader).read(&mut byte)? == 0)
    })
    .await?
}

async fn fetched(facts: &TrustedFacts) -> Result<(Response, [Option<String>; 2])> {
    let (local, remote) = sides(facts.clone()).await?;
    let mut shown = Vec::new();
    let mut listings = Vec::new();
    let mut answer = None;
    for side in [&local, &remote] {
        let response = bounded(
            "the fetch",
            side.store.request(Request::FetchMirror {
                token: None,
                all_refs: false,
            }),
        )
        .await;
        shown.push(side.shown(&response));
        let mirror = mirror_path(&side.fixture.root(), facts)?;
        listings.push(mirror.exists().then(|| refs(&mirror)).transpose()?);
        answer.get_or_insert(response);
    }
    assert_eq!(shown[0], shown[1]);
    let remote_listing = listings.pop().flatten();
    let local_listing = listings.pop().flatten();
    Ok((
        answer.context("the local answer")?,
        [local_listing, remote_listing],
    ))
}

#[tokio::test]
async fn remote_fetch_mirror_matches_in_process() -> Result<()> {
    let upstream = Upstream::new()?;
    let (answer, [local, remote]) = fetched(&upstream.facts()?).await?;
    assert_eq!(answer, done());
    assert_eq!(local, remote);
    let listing = remote.context("no mirror after the fetch")?;
    assert!(
        listing.contains(&upstream.sha),
        "the mirror lacks the upstream commit: {listing}"
    );
    let (answer, [local, remote]) = fetched(&absent()?).await?;
    assert!(matches!(answer, Response::Failed { .. }), "{answer:?}");
    assert_eq!(local, remote);
    Ok(())
}

#[tokio::test]
async fn remote_begin_and_seal_cache_match_in_process() -> Result<()> {
    let (local, remote) = sides(facts_of(BRANCH)?).await?;
    let mut refused = Vec::new();
    for side in [&local, &remote] {
        let response = bounded("the upload", put(&side.store, "k-1", TAR)).await;
        assert_eq!(
            response,
            Response::Published {
                scope: "refs/heads/main".to_owned()
            }
        );
        assert_eq!(fs::read(side.fixture.entry("k-1")?.join("data.tar"))?, TAR);
        let mut upload = begin_on(&side.store, "k-2").await?;
        let mut writer = upload.take_writer().context("the pipe")?;
        assert!(fcntl_getfd(&writer)?.contains(FdFlags::CLOEXEC));
        tokio::task::spawn_blocking(move || writer.write_all(b"abc")).await??;
        let response = bounded("the short seal", upload.seal(10)).await;
        refused.push(side.shown(&response));
        assert!(!side.fixture.entry("k-2")?.exists());
        assert_eq!(side.fixture.incoming_names(), Vec::<String>::new());
    }
    assert_eq!(refused[0], refused[1]);
    assert!(
        refused[0].contains("held 3 bytes, not the 10 the sender sealed"),
        "{}",
        refused[0]
    );
    Ok(())
}

#[tokio::test]
async fn remote_abort_cache_matches_in_process() -> Result<()> {
    let (local, remote) = sides(facts_of(BRANCH)?).await?;
    for side in [&local, &remote] {
        let mut upload = begin_on(&side.store, "k-1").await?;
        write_all(&mut upload, b"abc".to_vec()).await?;
        assert_eq!(bounded("the abort", upload.abort()).await, done());
        side.fixture.assert_nothing_published();
        side.fixture.assert_no_leftover();
    }
    Ok(())
}

#[tokio::test]
async fn remote_touch_cache_matches_in_process() -> Result<()> {
    let (local, remote) = sides(facts_of(BRANCH)?).await?;
    let mut unknown = Vec::new();
    for side in [&local, &remote] {
        let response = put(&side.store, "k-1", TAR).await;
        assert!(
            matches!(response, Response::Published { .. }),
            "{response:?}"
        );
        assert_eq!(touch(&side.store, "k-1").await, done());
        unknown.push(side.shown(&touch(&side.store, "k-unknown").await));
    }
    assert_eq!(unknown[0], unknown[1]);
    assert!(
        unknown[0].contains("open the cache entry"),
        "{}",
        unknown[0]
    );
    Ok(())
}

#[tokio::test]
async fn the_client_refuses_a_descriptor_on_any_other_answer() -> Result<()> {
    let (near, far) = pair()?;
    let (reader, writer) = std::io::pipe()?;
    let mut peer = stream(far)?;
    let hello = encode(&Response::Hello(Box::new(facts_of(BRANCH)?)))?;
    peer.write_all(&hello).await?;
    let client = bounded("the hello", BrokerClient::connect(near)).await?;
    let answers = encode(&done())?;
    tokio::spawn(answer_forever(peer, writer, answers));
    let first = bounded("the first call", client.call(unknown_touch())).await;
    assert!(
        matches!(first, Err(RemoteError::Unexpected(_))),
        "a descriptor on a Done answer was accepted"
    );
    assert!(
        closed(&reader).await?,
        "the received descriptor stayed open"
    );
    let second = bounded("the second call", client.call(unknown_touch())).await;
    assert!(
        second.is_err(),
        "the connection stayed usable after a bad answer"
    );
    Ok(())
}

async fn answer_forever(
    mut peer: tokio::net::UnixStream,
    pipe: std::io::PipeWriter,
    answers: Vec<u8>,
) -> Result<()> {
    let mut pipe = Some(pipe);
    loop {
        let mut prefix = [0_u8; 4];
        peer.read_exact(&mut prefix).await?;
        let mut body = vec![0_u8; usize::try_from(u32::from_be_bytes(prefix))?];
        peer.read_exact(&mut body).await?;
        decode::<Request>(&body)?;
        match pipe.take() {
            Some(pipe) => {
                peer.async_io(Interest::WRITABLE, || pass(&peer, &answers, &pipe))
                    .await?;
            }
            None => peer.write_all(&answers).await?,
        }
    }
}

fn unknown_touch() -> Request {
    Request::TouchCache {
        scope: "refs/heads/main".to_owned(),
        key: "k-unknown".to_owned(),
        version: version(),
    }
}

#[tokio::test]
async fn a_dropped_call_does_not_desynchronize_the_connection() -> Result<()> {
    let remote = Side::remote(facts_of(BRANCH)?).await?;
    let response = put(&remote.store, "k-1", TAR).await;
    assert!(
        matches!(response, Response::Published { .. }),
        "{response:?}"
    );
    tokio::select! {
        biased;
        _ = touch(&remote.store, "k-unknown") => bail!("the call answered before it was dropped"),
        () = ready(()) => {}
    }
    assert_eq!(
        bounded("the second call", touch(&remote.store, "k-1")).await,
        done()
    );
    let digest = version();
    tokio::select! {
        biased;
        _ = remote.store.begin_cache("k-2", &digest) => bail!("the begin answered before it was dropped"),
        () = ready(()) => {}
    }
    let upload = bounded("the next begin", begin_on(&remote.store, "k-3")).await?;
    assert_eq!(bounded("the abort", upload.abort()).await, done());
    assert_eq!(remote.fixture.incoming_names(), Vec::<String>::new());
    Ok(())
}

#[tokio::test]
async fn a_dropped_cache_upload_releases_the_upload() -> Result<()> {
    let (local, remote) = sides(facts_of(BRANCH)?).await?;
    for side in [&local, &remote] {
        drop(begin_on(&side.store, "k-1").await?);
        let next = bounded("the next begin", begin_on(&side.store, "k-2")).await?;
        assert_eq!(bounded("the abort", next.abort()).await, done());
        side.fixture.assert_nothing_published();
        side.fixture.assert_no_leftover();
    }
    Ok(())
}
