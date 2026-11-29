// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinHandle;
use tokio::time::{sleep, timeout};
use velnor_runner::protocol::{OAuthAccessToken, OAuthClient, TokenBackoff};

use super::protocol_oauth::{decoded_config, oauth_credentials};
use super::support::{Reply, TestServer};

const LIMIT: usize = 64 * 1024;
const TOKEN_PATH: &str = "/oauth/token";
const CHUNK: usize = 16 * 1024;
const ENDLESS_BODY: usize = 8 * 1024 * 1024;
const WAIT: Duration = Duration::from_secs(30);

fn token_body_of(length: usize) -> Vec<u8> {
    let head = r#"{"access_token":"sentinel-access-token","pad":""#;
    let tail = r#""}"#;
    let padding = length - head.len() - tail.len();
    format!("{head}{}{tail}", "a".repeat(padding)).into_bytes()
}

async fn exchange(url: &str) -> Result<OAuthAccessToken> {
    let credentials = oauth_credentials(&decoded_config(url)?)?;
    timeout(
        WAIT,
        OAuthClient::new(TokenBackoff::IMMEDIATE).exchange_client_credentials(&credentials),
    )
    .await
    .context("the exchange did not finish")?
}

async fn exchange_with_body_of(length: usize) -> Result<OAuthAccessToken> {
    let server = TestServer::start().await?;
    let body = token_body_of(length);
    server.respond("POST", TOKEN_PATH, move |_| {
        Reply::bytes(200, "application/json", body.clone())
    })?;
    exchange(&format!("{}{TOKEN_PATH}", server.uri())).await
}

async fn read_request(stream: &mut TcpStream) -> Result<()> {
    let mut received = Vec::new();
    let mut chunk = [0_u8; 4096];
    loop {
        let read = stream.read(&mut chunk).await.context("read the request")?;
        if read == 0 {
            bail!("the client closed before it finished the request");
        }
        received.extend_from_slice(&chunk[..read]);
        let Some(end) = received.windows(4).position(|window| window == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&received[..end]).to_lowercase();
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length:"))
            .and_then(|value| value.trim().parse::<usize>().ok())
            .unwrap_or(0);
        if received.len() >= end + 4 + length {
            return Ok(());
        }
    }
}

async fn endless_body_server() -> Result<(String, JoinHandle<usize>)> {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .context("bind the endless server")?;
    let url = format!("http://{}{TOKEN_PATH}", listener.local_addr()?);
    let writer = tokio::spawn(async move {
        let mut written = 0;
        let Ok((mut stream, _)) = listener.accept().await else {
            return written;
        };
        if read_request(&mut stream).await.is_err() {
            return written;
        }
        let head = "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ntransfer-encoding: chunked\r\nconnection: close\r\n\r\n";
        if stream.write_all(head.as_bytes()).await.is_err() {
            return written;
        }
        let mut frame = format!("{CHUNK:x}\r\n").into_bytes();
        frame.extend(std::iter::repeat_n(b'a', CHUNK));
        frame.extend_from_slice(b"\r\n");
        while written < ENDLESS_BODY {
            if stream.write_all(&frame).await.is_err() {
                break;
            }
            written += CHUNK;
            sleep(Duration::from_millis(1)).await;
        }
        if written >= ENDLESS_BODY {
            stream.write_all(b"0\r\n\r\n").await.ok();
        }
        written
    });
    Ok((url, writer))
}

#[tokio::test]
async fn an_oauth_response_of_the_limit_is_accepted() -> Result<()> {
    let token = exchange_with_body_of(LIMIT).await?;

    assert_eq!(token.token, "sentinel-access-token");
    Ok(())
}

#[tokio::test]
async fn an_oauth_response_one_byte_over_the_limit_is_refused() -> Result<()> {
    let error = exchange_with_body_of(LIMIT + 1)
        .await
        .err()
        .context("a response over the limit must be refused")?;

    assert!(
        format!("{error:#}").contains("exceeded 65536 bytes"),
        "{error:#}"
    );
    Ok(())
}

#[tokio::test]
async fn an_oauth_response_is_refused_before_the_whole_body_is_read() -> Result<()> {
    let (url, writer) = endless_body_server().await?;

    let error = exchange(&url)
        .await
        .err()
        .context("an endless response must be refused")?;

    assert!(
        format!("{error:#}").contains("exceeded 65536 bytes"),
        "{error:#}"
    );
    let written = timeout(WAIT, writer)
        .await
        .context("the server did not notice the closed connection")?
        .context("the server task failed")?;
    assert!(
        written < 1024 * 1024,
        "the server wrote {written} bytes before the client gave up"
    );
    Ok(())
}

#[tokio::test]
async fn a_retryable_status_discards_its_body_without_a_size_or_encoding_error() -> Result<()> {
    for status in [429, 500, 502, 503, 504] {
        for (name, body) in [
            ("oversized", vec![b'a'; LIMIT * 2]),
            ("not UTF-8", vec![0xff, 0xfe, 0xfd]),
        ] {
            let server = TestServer::start().await?;
            let success = token_body_of(256);
            let calls = AtomicUsize::new(0);
            server.respond("POST", TOKEN_PATH, move |_| {
                if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                    Reply::bytes(status, "application/json", body.clone())
                } else {
                    Reply::bytes(200, "application/json", success.clone())
                }
            })?;

            let token = exchange(&format!("{}{TOKEN_PATH}", server.uri()))
                .await
                .with_context(|| format!("{status} with a {name} body must be retried"))?;

            assert_eq!(token.token, "sentinel-access-token", "{status} {name}");
            assert_eq!(server.requests_to("POST", TOKEN_PATH)?.len(), 2);
        }
    }
    Ok(())
}

#[tokio::test]
async fn an_oauth_response_that_is_not_utf8_is_refused() -> Result<()> {
    let server = TestServer::start().await?;
    server.respond("POST", TOKEN_PATH, |_| {
        Reply::bytes(200, "application/json", vec![b'{', 0xff, 0xfe, b'}'])
    })?;

    let error = exchange(&format!("{}{TOKEN_PATH}", server.uri()))
        .await
        .err()
        .context("a body that is not UTF-8 must be refused")?;

    assert!(
        format!("{error:#}").contains("not valid UTF-8"),
        "{error:#}"
    );
    Ok(())
}
