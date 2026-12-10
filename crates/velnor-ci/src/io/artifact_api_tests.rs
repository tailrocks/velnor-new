// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::thread;
use std::time::Duration;

use super::{ArtifactApi, Bound, TRANSFER_TIMEOUT};
use crate::github::Repo;
use crate::io::http::DEFAULT_TIMEOUT;

#[test]
fn the_reuse_bound_is_a_thirty_second_single_attempt_and_the_default_is_untouched() {
    assert_eq!(Bound::REUSE.timeout, Duration::from_secs(30));
    assert_eq!(Bound::REUSE.attempts, 1);
    assert_eq!(Bound::DEFAULT.timeout, DEFAULT_TIMEOUT);
    assert_eq!(Bound::DEFAULT.attempts, 3);
}

#[test]
fn only_the_sealed_bound_gives_a_download_the_thirty_minutes_the_sealed_upload_gets() {
    assert_eq!(Bound::SEALED.download_timeout, Duration::from_mins(30));
    assert_eq!(Bound::SEALED.download_timeout, TRANSFER_TIMEOUT);
    assert_eq!(Bound::SEALED.timeout, DEFAULT_TIMEOUT);
    assert_eq!(Bound::DEFAULT.download_timeout, DEFAULT_TIMEOUT);
    assert_eq!(Bound::REUSE.download_timeout, Duration::from_secs(30));
}

fn slow_archive_server(delay: Duration) -> (String, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let api = format!("http://{}", listener.local_addr().expect("address"));
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("request");
        let mut reader = BufReader::new(&stream);
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).expect("request header");
            if line == "\r\n" || line.is_empty() {
                break;
            }
        }
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n")
            .expect("headers");
        stream.flush().expect("flush");
        thread::sleep(delay);
        drop(stream.write_all(b"abcd"));
    });
    (api, server)
}

#[test]
fn an_archive_body_slower_than_the_request_timeout_downloads_within_the_download_timeout() {
    let (api, server) = slow_archive_server(Duration::from_millis(900));
    let bound = Bound {
        timeout: Duration::from_millis(300),
        download_timeout: Duration::from_secs(10),
        attempts: 1,
    };
    let client = ArtifactApi::new(api, "token".to_owned(), bound);
    let repo = Repo::parse("acme/lib").expect("repo");
    let scratch = std::env::temp_dir().join(crate::io::handoff::unique(".velnor-slow-archive"));
    let mut body = String::new();
    client
        .download_limited(&repo, 1, &scratch, 1024)
        .expect("download")
        .read_to_string(&mut body)
        .expect("body");
    assert_eq!(body, "abcd");
    server.join().expect("server");
}

#[test]
fn a_divisor_shortens_each_budget_and_never_takes_one_to_zero() {
    let divided = Bound::SEALED.divided(1000);
    assert_eq!(divided.timeout, Duration::from_millis(300));
    assert_eq!(divided.download_timeout, Duration::from_millis(1800));
    let floored = Bound::REUSE.divided(u32::MAX);
    assert_eq!(floored.timeout, Duration::from_millis(1));
    assert_eq!(floored.download_timeout, Duration::from_millis(1));
    assert_eq!(Bound::SEALED.divided(0), Bound::SEALED);
    assert_eq!(Bound::SEALED.divided(1), Bound::SEALED);
}
