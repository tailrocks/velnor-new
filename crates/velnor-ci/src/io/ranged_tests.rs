// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Read;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ureq::http::Response;
use ureq::tls::RootCerts;

use super::{Policy, Request, download, unlinked};
use crate::error::CiError;

#[path = "ranged/fixture.rs"]
mod fixture;

use fixture::{
    Reply, SIZE, Server, api_for, cut, data, first_of_second_part, partial, ranges, redirect,
    serve, status,
};

const TOKEN: &str = "secret-token";
const SIGNATURE: &str = "secret-signature";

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
    for refusal in ["403 Forbidden", "618 jwt:expired"] {
        expires_with(refusal);
    }
}

fn expires_with(refusal: &'static str) {
    let cut_once = AtomicU32::new(0);
    let storage = serve(move |seen| {
        let old = seen.target.ends_with("sig=1");
        if old && first_of_second_part(seen, &cut_once) {
            cut(seen, 500)
        } else if old && cut_once.load(Ordering::SeqCst) > 0 && seen.range == Some((2500, 3999)) {
            status(refusal)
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

#[test]
fn a_slow_single_stream_that_keeps_moving_is_not_dropped() {
    let storage = serve(|_| {
        let headers = format!("200 OK\r\nContent-Length: {SIZE}\r\n");
        Reply::Slow(headers, data())
    });
    let mut strict = policy();
    strict.stall_bytes = 1 << 20;
    assert_eq!(
        fetch(&api_for(&storage.url), strict, 1 << 20).expect("download"),
        data()
    );
    assert_eq!(storage.seen().len(), 1);
}

#[test]
fn a_shorter_ranged_answer_after_a_cut_stream_leaves_no_stale_bytes() {
    let tries = AtomicU32::new(0);
    let storage = serve(move |seen| {
        if tries.fetch_add(1, Ordering::SeqCst) == 0 {
            let headers = format!("200 OK\r\nContent-Length: {SIZE}\r\n");
            Reply::Full(headers, data()[..6000].to_vec())
        } else {
            let (first, last) = seen.range.expect("range");
            let (headers, body) = partial(first, last.min(3999), 4000);
            Reply::Full(headers, body)
        }
    });
    let bytes = fetch(&api_for(&storage.url), policy(), 1 << 20).expect("download");
    assert_eq!(bytes, data()[..4000]);
}
