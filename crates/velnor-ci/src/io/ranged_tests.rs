// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! An API that redirects to range storage, both on localhost, with the faults of a slow and
//! unreliable store.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use ureq::http::Response;
use ureq::tls::RootCerts;

use super::{Policy, Request, download, unlinked};
use crate::error::CiError;

const SIZE: usize = 8000;
const TOKEN: &str = "secret-token";
const SIGNATURE: &str = "secret-signature";

#[derive(Clone, Debug)]
struct Seen {
    target: String,
    headers: String,
    /// The `Range` header as `first-last`.
    range: Option<(usize, usize)>,
}

enum Reply {
    /// Headers and the whole body.
    Full(String, Vec<u8>),
    /// Headers, some of the body, then silence on an open connection.
    Stall(String, Vec<u8>),
    /// Headers, then one byte every 50 ms.
    Trickle(String, Vec<u8>),
    /// Close without answering.
    Drop,
}

struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

impl Server {
    fn seen(&self) -> Vec<Seen> {
        self.seen.lock().expect("log").clone()
    }
}

fn serve(handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> Server {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let url = format!("http://{}", listener.local_addr().expect("address"));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (log, handler) = (Arc::clone(&seen), Arc::new(handler));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let (log, handler) = (Arc::clone(&log), Arc::clone(&handler));
            thread::spawn(move || answer(stream, &log, &*handler));
        }
    });
    Server { url, seen }
}

fn answer(mut stream: TcpStream, log: &Mutex<Vec<Seen>>, handler: &dyn Fn(&Seen) -> Reply) {
    let mut reader = BufReader::new(&stream);
    let mut lines = Vec::new();
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line).unwrap_or(0) == 0 || line == "\r\n" {
            break;
        }
        lines.push(line.to_ascii_lowercase());
    }
    let Some(first) = lines.first() else { return };
    let seen = Seen {
        target: first.split(' ').nth(1).unwrap_or_default().to_owned(),
        headers: lines.concat(),
        range: lines.iter().find_map(|line| {
            let (a, b) = line.strip_prefix("range: bytes=")?.trim().split_once('-')?;
            Some((a.parse().ok()?, b.parse().ok()?))
        }),
    };
    log.lock().expect("log").push(seen.clone());
    let head = |head: String| format!("HTTP/1.1 {head}Connection: close\r\n\r\n").into_bytes();
    match handler(&seen) {
        Reply::Full(headers, body) => {
            drop(stream.write_all(&head(headers)));
            drop(stream.write_all(&body));
        }
        Reply::Stall(headers, body) => {
            drop(stream.write_all(&head(headers)));
            drop(stream.write_all(&body));
            thread::sleep(Duration::from_secs(5));
        }
        Reply::Trickle(headers, body) => {
            drop(stream.write_all(&head(headers)));
            for byte in body.iter().take(100) {
                if stream.write_all(&[*byte]).is_err() {
                    break;
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
        Reply::Drop => {}
    }
}

fn data() -> Vec<u8> {
    (0..SIZE)
        .map(|i| u8::try_from(i % 251).expect("byte"))
        .collect()
}

fn status(line: &str) -> Reply {
    Reply::Full(format!("{line}\r\nContent-Length: 0\r\n"), Vec::new())
}

fn redirect(to: &str) -> Reply {
    Reply::Full(
        format!("302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n"),
        Vec::new(),
    )
}

/// The headers of a 206 for `first..=last` of `total`, and its bytes.
fn partial(first: usize, last: usize, total: usize) -> (String, Vec<u8>) {
    let headers = format!(
        "206 Partial Content\r\nContent-Range: bytes {first}-{last}/{total}\r\nContent-Length: {}\r\n",
        last - first + 1
    );
    (headers, data()[first..=last].to_vec())
}

fn ranges(seen: &Seen) -> Reply {
    let (first, last) = seen.range.expect("range");
    let (headers, body) = partial(first, last.min(SIZE - 1), SIZE);
    Reply::Full(headers, body)
}

/// A 206 that promises the whole range and sends `sent` bytes of it.
fn cut(seen: &Seen, sent: usize) -> Reply {
    let (first, last) = seen.range.expect("range");
    let (headers, body) = partial(first, last, SIZE);
    Reply::Full(headers, body[..sent].to_vec())
}

/// Whether this is the first request of the part that starts at byte 2000.
fn first_of_second_part(seen: &Seen, done: &AtomicU32) -> bool {
    seen.range == Some((2000, 3999)) && done.fetch_add(1, Ordering::SeqCst) == 0
}

fn api_for(storage: &str) -> Server {
    let location = format!("{storage}/blob?sig={SIGNATURE}");
    serve(move |_| redirect(&location))
}

fn policy() -> Policy {
    let mut policy = Policy::new(Duration::from_secs(20), Duration::from_secs(5), 3);
    policy.parts = 4;
    policy.min_part = 1000;
    policy.stall_window = Duration::from_millis(300);
    policy.stall_bytes = 100;
    policy.backoff = Duration::from_millis(1);
    policy
}

fn fetch(api: &Server, policy: Policy, limit: u64) -> Result<Vec<u8>, CiError> {
    let refused = |response: &mut Response<ureq::Body>| match response.status().as_u16() {
        404 | 410 => CiError::missing("refused"),
        _ => CiError::new("refused"),
    };
    let request = Request {
        url: format!("{}/archive", api.url),
        headers: vec![
            ("Authorization", format!("Bearer {TOKEN}")),
            ("Accept", "application/octet-stream".to_owned()),
        ],
        what: "GET /archive".to_owned(),
        roots: RootCerts::WebPki,
        refused: &refused,
    };
    let scratch = std::env::temp_dir().join(crate::io::handoff::unique(".velnor-ranged"));
    let mut file = unlinked(&scratch).expect("scratch");
    let size = download(&request, policy, limit, &file)?;
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).expect("read");
    assert_eq!(u64::try_from(bytes.len()).expect("length"), size);
    Ok(bytes)
}

fn asked(storage: &Server) -> Vec<(usize, usize)> {
    storage
        .seen()
        .iter()
        .filter_map(|seen| seen.range)
        .collect()
}

#[test]
fn the_parts_cover_the_file_once_and_storage_never_sees_the_token() {
    let storage = serve(ranges);
    let api = api_for(&storage.url);
    assert_eq!(fetch(&api, policy(), 1 << 20).expect("download"), data());
    let mut parts = asked(&storage);
    parts.sort_unstable();
    assert_eq!(
        parts,
        [(0, 0), (0, 1999), (2000, 3999), (4000, 5999), (6000, 7999)]
    );
    let token = format!("authorization: bearer {TOKEN}");
    assert!(api.seen()[0].headers.contains(&token));
    assert!(
        storage
            .seen()
            .iter()
            .all(|s| !s.headers.contains("authorization:"))
    );
}

#[test]
fn a_cut_connection_resumes_where_it_stopped_even_with_one_attempt() {
    let done = AtomicU32::new(0);
    let storage = serve(move |seen| {
        if first_of_second_part(seen, &done) {
            cut(seen, 500)
        } else {
            ranges(seen)
        }
    });
    let api = api_for(&storage.url);
    let mut single = policy();
    single.attempts = 1;
    assert_eq!(fetch(&api, single, 1 << 20).expect("download"), data());
    assert!(
        asked(&storage).contains(&(2500, 3999)),
        "{:?}",
        asked(&storage)
    );
}

#[test]
fn a_silent_connection_is_dropped_and_resumed() {
    let done = AtomicU32::new(0);
    let storage = serve(move |seen| {
        if first_of_second_part(seen, &done) {
            let (headers, body) = partial(2000, 3999, SIZE);
            Reply::Stall(headers, body[..500].to_vec())
        } else {
            ranges(seen)
        }
    });
    let api = api_for(&storage.url);
    assert_eq!(fetch(&api, policy(), 1 << 20).expect("download"), data());
    assert!(
        asked(&storage).contains(&(2500, 3999)),
        "{:?}",
        asked(&storage)
    );
}

#[test]
fn a_trickle_below_the_stall_rate_is_dropped_and_resumed() {
    let done = AtomicU32::new(0);
    let storage = serve(move |seen| {
        if first_of_second_part(seen, &done) {
            let (headers, body) = partial(2000, 3999, SIZE);
            Reply::Trickle(headers, body)
        } else {
            ranges(seen)
        }
    });
    let api = api_for(&storage.url);
    assert_eq!(fetch(&api, policy(), 1 << 20).expect("download"), data());
    let resumed = asked(&storage)
        .iter()
        .any(|&(first, last)| last == 3999 && first > 2000 && first < 2100);
    assert!(resumed, "{:?}", asked(&storage));
}

#[test]
fn a_server_without_ranges_gives_one_stream_that_restarts_when_it_is_cut() {
    let tries = AtomicU32::new(0);
    let storage = serve(move |_| {
        let headers = format!("200 OK\r\nContent-Length: {SIZE}\r\n");
        let sent = if tries.fetch_add(1, Ordering::SeqCst) == 0 {
            3000
        } else {
            SIZE
        };
        Reply::Full(headers, data()[..sent].to_vec())
    });
    let api = api_for(&storage.url);
    assert_eq!(fetch(&api, policy(), 1 << 20).expect("download"), data());
    assert_eq!(storage.seen().len(), 2);
}

#[test]
fn a_body_over_the_limit_is_refused_with_and_without_ranges() {
    let storage = serve(ranges);
    let error = fetch(&api_for(&storage.url), policy(), 7999).expect_err("over");
    assert!(error.to_string().contains("larger than 7999"), "{error}");
    assert_eq!(asked(&storage), [(0, 0)]);

    let unsized_body = serve(|_| Reply::Full("200 OK\r\n".to_owned(), data()));
    let error = fetch(&api_for(&unsized_body.url), policy(), 7999).expect_err("over");
    assert!(error.to_string().contains("larger than 7999"), "{error}");
}

#[test]
fn a_part_with_another_total_or_another_range_fails() {
    for (first_offset, total, expected) in
        [(0, SIZE + 1, "total of 8001"), (1, SIZE, "another range")]
    {
        let storage = serve(move |seen| {
            if seen.range == Some((2000, 3999)) {
                let (headers, body) = partial(2000 + first_offset, 3999, total);
                Reply::Full(headers, body)
            } else {
                ranges(seen)
            }
        });
        let error = fetch(&api_for(&storage.url), policy(), 1 << 20).expect_err("wrong");
        assert!(error.to_string().contains(expected), "{error}");
    }
}

#[test]
fn an_expired_signed_url_is_replaced_by_a_fresh_one() {
    let cut_once = AtomicU32::new(0);
    let storage = serve(move |seen| {
        let old = seen.target.ends_with("sig=1");
        if old && first_of_second_part(seen, &cut_once) {
            cut(seen, 500)
        } else if old && cut_once.load(Ordering::SeqCst) > 0 && seen.range == Some((2500, 3999)) {
            status("403 Forbidden")
        } else {
            ranges(seen)
        }
    });
    let issued = AtomicU32::new(0);
    let base = storage.url.clone();
    let api = serve(move |_| {
        let n = issued.fetch_add(1, Ordering::SeqCst) + 1;
        redirect(&format!("{base}/blob?sig={n}"))
    });
    let mut single = policy();
    single.attempts = 1;
    assert_eq!(fetch(&api, single, 1 << 20).expect("download"), data());
    assert_eq!(api.seen().len(), 2);
    assert!(storage.seen().iter().any(|s| s.target.ends_with("sig=2")));
}

#[test]
fn parts_that_keep_failing_end_without_naming_the_url_or_the_token() {
    // No progress at all, a byte of progress each time, and a refusal after the URL served.
    for fault in ["500", "one byte", "403"] {
        let storage = serve(move |seen| match (seen.range, fault) {
            (Some((0, 0)), _) => ranges(seen),
            (_, "one byte") => cut(seen, 1),
            (Some((0, _)), "500") => Reply::Drop,
            (_, "500") => {
                let body = format!("bad request for {}", seen.target).into_bytes();
                let headers = format!(
                    "500 Internal Server Error\r\nContent-Length: {}\r\n",
                    body.len()
                );
                Reply::Full(headers, body)
            }
            _ => status("403 Forbidden"),
        });
        let api = api_for(&storage.url);
        let error = fetch(&api, policy(), 1 << 20).expect_err(fault).to_string();
        assert!(
            error.contains("failed after") || error.contains("fresh URLs"),
            "{error}"
        );
        for secret in [TOKEN, SIGNATURE, "sig=", &storage.url] {
            assert!(!error.contains(secret), "{fault}: {error}");
        }
        assert!(
            storage.seen().len() < 200,
            "{fault}: {}",
            storage.seen().len()
        );
    }
}

#[test]
fn an_expired_artifact_is_missing_at_once_and_an_unreadable_one_is_asked_again() {
    let gone = serve(|_| status("410 Gone"));
    assert!(
        fetch(&gone, policy(), 1 << 20)
            .expect_err("410")
            .is_missing()
    );
    assert_eq!(gone.seen().len(), 1);

    let never = serve(|_| status("404 Not Found"));
    assert!(
        fetch(&never, policy(), 1 << 20)
            .expect_err("404")
            .is_missing()
    );
    assert_eq!(never.seen().len(), 3);

    let storage = serve(ranges);
    let location = format!("{}/blob", storage.url);
    let tries = AtomicU32::new(0);
    let late = serve(move |_| {
        if tries.fetch_add(1, Ordering::SeqCst) == 0 {
            status("404 Not Found")
        } else {
            redirect(&location)
        }
    });
    assert_eq!(fetch(&late, policy(), 1 << 20).expect("download"), data());
}

#[test]
fn redirects_are_followed_without_the_token_and_with_the_other_headers() {
    let storage = serve(ranges);
    let location = format!("{}/blob?sig=1", storage.url);
    let base = Arc::new(Mutex::new(String::new()));
    let own = Arc::clone(&base);
    let api = serve(move |seen| {
        if seen.target == "/archive" {
            redirect(&format!("{}/renamed", own.lock().expect("base")))
        } else {
            redirect(&location)
        }
    });
    base.lock().expect("base").clone_from(&api.url);
    assert_eq!(fetch(&api, policy(), 1 << 20).expect("download"), data());
    let hops = api.seen();
    assert_eq!(hops.len(), 2);
    for seen in hops.iter().skip(1).chain(&storage.seen()) {
        assert!(!seen.headers.contains("authorization:"), "{seen:?}");
        assert!(seen.headers.contains("accept: application/octet-stream"));
    }
}
