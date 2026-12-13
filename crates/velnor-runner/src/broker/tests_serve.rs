// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::{PipeWriter, Write as _};
use std::os::fd::OwnedFd;
use std::path::Path;
use std::time::{Duration, SystemTime};

use anyhow::{Context, Result};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _, Interest};
use tokio::net::UnixStream;
use velnor_cache_rules::Scope;

use super::cache::{ACCESSED, CacheOwner, entry_dir};
use super::proto::{Denied, FrameError, MAX_FRAME, Request, Response, Token, decode, encode};
use super::remote::read_reply;
use super::serve::{Limits, pass, serve_with, stream};
use super::tests::{BRANCH, FORK, Fixture, TAR, facts_of, upload, version};
use super::tests_remote::{Server, Side, bounded, closed, done, pair, put, serving, touch};
use super::{Broker, BrokerClient, RemoteError};

const OVERSIZED: &str = "the request is empty or larger than 65536 bytes";
const NOT_A_REQUEST: &str = "the frame is not a valid broker request";

struct Raw {
    stream: UnixStream,
    hello: Response,
}

impl Raw {
    async fn open(fixture: &Fixture) -> Result<(Self, Server)> {
        Self::open_within(fixture, Limits::JOB).await
    }

    async fn open_within(fixture: &Fixture, limits: Limits) -> Result<(Self, Server)> {
        let (near, socket) = pair()?;
        let broker = fixture.broker.clone();
        let server = tokio::spawn(async move { serve_with(near, &broker, limits).await });
        let stream = stream(socket)?;
        let (hello, fds) = bounded("the hello", read_reply(&stream)).await?;
        assert!(fds.is_empty());
        Ok((Self { stream, hello }, server))
    }

    async fn bytes(&mut self, bytes: &[u8]) -> Result<()> {
        Ok(self.stream.write_all(bytes).await?)
    }

    async fn json(&mut self, body: &str) -> Result<()> {
        let mut frame = u32::try_from(body.len())?.to_be_bytes().to_vec();
        frame.extend_from_slice(body.as_bytes());
        self.bytes(&frame).await
    }

    async fn request(&mut self, request: &Request) -> Result<()> {
        self.bytes(&encode(request)?).await
    }

    async fn reply(&self) -> Result<(Response, Vec<OwnedFd>)> {
        Ok(bounded("the reply", read_reply(&self.stream)).await?)
    }

    async fn answer(&self) -> Result<Response> {
        let (response, fds) = self.reply().await?;
        assert!(fds.is_empty());
        Ok(response)
    }

    async fn ended(&mut self) -> Result<bool> {
        let mut byte = [0_u8; 1];
        Ok(bounded("the end of the stream", self.stream.read(&mut byte)).await? == 0)
    }
}

async fn returned(server: Server) -> Result<()> {
    Ok(bounded("serve to return", server).await??)
}

fn failed_with(response: &Response, text: &str) -> bool {
    matches!(response, Response::Failed { message } if message == text)
}

fn touch_json(extra: &str) -> String {
    format!(
        r#"{{"touch_cache":{{"scope":"refs/heads/main","key":"k-1","version":"{}"{extra}}}}}"#,
        version()
    )
}

#[tokio::test]
async fn serve_sends_hello_with_the_trusted_facts_first() -> Result<()> {
    let fixture = Fixture::new()?;
    let (raw, _server) = Raw::open(&fixture).await?;
    assert_eq!(raw.hello, Response::Hello(Box::new(fixture.facts.clone())));
    let (socket, _served) = serving(&fixture)?;
    let client = bounded("the client hello", BrokerClient::connect(socket)).await?;
    assert_eq!(client.facts(), &fixture.facts);

    let (near, far) = pair()?;
    stream(far)?.write_all(&encode(&done())?).await?;
    let first = bounded(
        "a first frame that is not Hello",
        BrokerClient::connect(near),
    )
    .await;
    assert!(matches!(first, Err(RemoteError::NoHello)));

    let (near, far) = pair()?;
    let (_reader, pipe) = std::io::pipe()?;
    let far = stream(far)?;
    let hello = encode(&Response::Hello(Box::new(fixture.facts.clone())))?;
    far.async_io(Interest::WRITABLE, || pass(&far, &hello, &pipe))
        .await?;
    let with_fd = bounded(
        "a Hello that carries a descriptor",
        BrokerClient::connect(near),
    )
    .await;
    assert!(matches!(with_fd, Err(RemoteError::NoHello)));
    Ok(())
}

#[tokio::test]
async fn an_oversized_request_is_answered_failed_and_ends_the_connection() -> Result<()> {
    let fixture = Fixture::new()?;
    for prefix in [65_537_u32, 0, u32::MAX] {
        let (mut raw, server) = Raw::open(&fixture).await?;
        raw.bytes(&prefix.to_be_bytes()).await?;
        let response = raw.answer().await?;
        assert!(failed_with(&response, OVERSIZED), "{prefix}: {response:?}");
        assert!(raw.ended().await?, "{prefix}: the connection stayed open");
        returned(server).await?;
    }
    let before = fixture.paths_in_the_store();
    let (mut raw, server) = Raw::open(&fixture).await?;
    raw.bytes(&100_u32.to_be_bytes()).await?;
    raw.bytes(&[b'{'; 10]).await?;
    drop(raw);
    returned(server).await?;
    assert_eq!(fixture.paths_in_the_store(), before);
    fixture.assert_no_leftover();
    Ok(())
}

#[tokio::test]
async fn a_request_with_an_unknown_field_is_refused_and_changes_nothing() -> Result<()> {
    let fixture = Fixture::new()?;
    let published = fixture.upload("k-1", TAR).await;
    assert!(matches!(published, Response::Published { .. }));
    let before = fixture.paths_in_the_store();
    let (mut raw, _server) = Raw::open(&fixture).await?;
    raw.json(&touch_json("")).await?;
    assert_eq!(raw.answer().await?, done());
    let refused = [
        touch_json(r#","repository_id":1"#),
        r#"{"fetch_mirror":{"token":null,"all_refs":false,"sha":"0123456789abcdef0123456789abcdef01234567"}}"#
            .to_owned(),
        format!(
            r#"{{"begin_cache":{{"key":"k","version":"{}","scope":"refs/heads/other"}}}}"#,
            version()
        ),
        r#"{"seal_cache":{"bytes":"CANARY-ghs_123"}}"#.to_owned(),
        r#"{"fetch_mirror":{"token":{"CANARY-ghs_123""#.to_owned(),
    ];
    for body in &refused {
        raw.json(body).await?;
        let response = raw.answer().await?;
        assert!(
            failed_with(&response, NOT_A_REQUEST),
            "{body}: {response:?}"
        );
    }
    assert_eq!(fixture.paths_in_the_store(), before);
    assert_eq!(fixture.incoming_names(), Vec::<String>::new());
    raw.json(&touch_json("")).await?;
    assert_eq!(raw.answer().await?, done());
    Ok(())
}

const OTHER: &str = r#"{"kind": "branch", "branch": "other"}"#;

fn stamp_of(entry: &Path) -> Result<SystemTime> {
    Ok(fs::metadata(entry.join(ACCESSED))?.modified()?)
}

#[tokio::test]
async fn a_request_cannot_choose_the_scope() -> Result<()> {
    let fork = Side::remote(facts_of(FORK)?).await?;
    let denied = fork.store.begin_cache("k-1", &version()).await;
    assert!(matches!(
        denied,
        Err(Response::Denied(Denied::ForkPullRequest))
    ));
    let main = Side::remote(facts_of(BRANCH)?).await?;
    let published = put(&main.store, "k-1", TAR).await;
    assert_eq!(
        published,
        Response::Published {
            scope: "refs/heads/main".to_owned()
        }
    );
    assert_eq!(touch(&main.store, "k-1").await, done());
    let other = Broker::new(facts_of(OTHER)?, main.fixture.root());
    assert!(matches!(
        upload(&other, "k-1", TAR).await,
        Response::Published { .. }
    ));
    let foreign = entry_dir(
        &main.fixture.root(),
        &CacheOwner::of(&main.fixture.facts),
        &Scope("refs/heads/other".to_owned()),
        &version(),
        "k-1",
    );
    let aged = SystemTime::now() - Duration::from_secs(3600);
    fs::File::open(foreign.join(ACCESSED))?.set_modified(aged)?;
    let before = stamp_of(&foreign)?;
    let refused = main
        .store
        .request(Request::TouchCache {
            scope: "refs/heads/other".to_owned(),
            key: "k-1".to_owned(),
            version: version(),
        })
        .await;
    assert!(matches!(refused, Response::Failed { .. }), "{refused:?}");
    assert_eq!(stamp_of(&foreign)?, before);
    assert_eq!(fs::read(foreign.join("data.tar"))?, TAR);
    assert!(main.fixture.entry("k-1")?.join("data.tar").is_file());
    Ok(())
}

#[tokio::test]
async fn a_peer_that_closes_mid_upload_publishes_nothing_and_leaves_no_upload() -> Result<()> {
    let fixture = Fixture::new()?;
    let (mut raw, server) = Raw::open(&fixture).await?;
    raw.request(&Request::BeginCache {
        key: "k-1".to_owned(),
        version: version(),
    })
    .await?;
    let (response, mut fds) = raw.reply().await?;
    assert_eq!(response, Response::Ready);
    let mut writer = PipeWriter::from(fds.pop().context("the upload pipe")?);
    writer.write_all(b"half")?;
    drop(raw);
    returned(server).await?;
    fixture.assert_nothing_published();
    fixture.assert_no_leftover();
    drop(writer);
    Ok(())
}

#[test]
fn frames_round_trip_and_enforce_the_size_bounds() -> Result<()> {
    assert_eq!(
        encode(&Request::AbortCache)?,
        b"\x00\x00\x00\x0d\"abort_cache\""
    );
    let token = |size: usize| Request::FetchMirror {
        token: Some(Token::new("x".repeat(size))),
        all_refs: false,
    };
    let overhead = encode(&token(0))?.len() - 4;
    let exact = encode(&token(MAX_FRAME - overhead))?;
    assert_eq!(exact[..4], 65_536_u32.to_be_bytes());
    assert_eq!(decode::<Request>(&exact[4..])?, token(MAX_FRAME - overhead));
    assert!(matches!(
        encode(&token(MAX_FRAME - overhead + 1)),
        Err(FrameError::Size)
    ));
    assert!(matches!(decode::<Request>(&[]), Err(FrameError::Size)));
    assert!(matches!(
        decode::<Request>(&vec![b' '; MAX_FRAME + 1]),
        Err(FrameError::Size)
    ));
    assert!(matches!(
        decode::<Request>(br#"{"abort_cache":1}"#),
        Err(FrameError::Json(_))
    ));
    Ok(())
}

#[tokio::test]
async fn a_descriptor_trickled_with_a_frame_ends_the_connection() -> Result<()> {
    let fixture = Fixture::new()?;
    let (mut raw, server) = Raw::open(&fixture).await?;
    let frame = encode(&Request::AbortCache)?;
    raw.bytes(&frame[..4]).await?;
    let mut readers = Vec::new();
    for fragment in frame[4..].chunks(2) {
        let (reader, pipe) = std::io::pipe()?;
        let sent = raw
            .stream
            .async_io(Interest::WRITABLE, || pass(&raw.stream, fragment, &pipe))
            .await;
        readers.push(reader);
        if sent.is_err() {
            break;
        }
    }
    let outcome = bounded("serve to end", server).await?;
    assert!(outcome.is_err(), "{outcome:?}");
    for reader in &readers {
        assert!(closed(reader).await?, "the server kept a descriptor");
    }
    let mut byte = [0_u8; 1];
    let read = bounded("the end of the stream", raw.stream.read(&mut byte)).await;
    assert!(matches!(read, Ok(0) | Err(_)), "{read:?}");
    Ok(())
}

const QUICK: Duration = Duration::from_millis(200);

#[tokio::test]
async fn a_frame_that_stalls_after_its_prefix_ends_the_connection_but_an_idle_one_stays()
-> Result<()> {
    let fixture = Fixture::new()?;
    let limits = Limits {
        read: QUICK,
        seal: Limits::JOB.seal,
    };
    let (mut raw, mut server) = Raw::open_within(&fixture, limits).await?;
    let idle = tokio::time::timeout(QUICK * 3, &mut server).await;
    assert!(idle.is_err(), "the idle connection was ended: {idle:?}");
    raw.bytes(&encode(&Request::AbortCache)?[..4]).await?;
    let outcome = bounded("serve to end", server).await?;
    assert!(
        matches!(&outcome, Err(error) if error.kind() == std::io::ErrorKind::TimedOut),
        "{outcome:?}"
    );
    assert!(raw.ended().await?);
    Ok(())
}

#[tokio::test]
async fn a_seal_that_never_finishes_is_failed_and_ends_the_connection() -> Result<()> {
    let fixture = Fixture::new()?;
    let limits = Limits {
        read: Limits::JOB.read,
        seal: QUICK,
    };
    let (mut raw, server) = Raw::open_within(&fixture, limits).await?;
    raw.request(&Request::BeginCache {
        key: "k-1".to_owned(),
        version: version(),
    })
    .await?;
    let (response, mut fds) = raw.reply().await?;
    assert_eq!(response, Response::Ready);
    let writer = PipeWriter::from(fds.pop().context("the upload pipe")?);
    raw.request(&Request::SealCache { bytes: 10 }).await?;
    let response = raw.answer().await?;
    assert!(
        matches!(&response, Response::Failed { message } if message.contains("did not finish in time")),
        "{response:?}"
    );
    returned(server).await?;
    fixture.assert_nothing_published();
    fixture.assert_no_leftover();
    drop(writer);
    Ok(())
}

#[tokio::test]
async fn a_connection_that_idles_between_requests_for_longer_than_the_frame_limit_stays_open()
-> Result<()> {
    let fixture = Fixture::new()?;
    let limits = Limits {
        read: QUICK,
        seal: Limits::JOB.seal,
    };
    let (mut raw, mut server) = Raw::open_within(&fixture, limits).await?;
    for _ in 0..2 {
        raw.request(&Request::AbortCache).await?;
        assert_eq!(raw.answer().await?, done());
        let idle = tokio::time::timeout(QUICK * 3, &mut server).await;
        assert!(idle.is_err(), "the idle connection was ended: {idle:?}");
    }
    raw.request(&Request::AbortCache).await?;
    assert_eq!(raw.answer().await?, done());
    Ok(())
}
