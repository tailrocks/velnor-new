// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::thread;

use super::super::artifact_api::{ArtifactApi, Bound};
use super::*;

fn api_answering(status: u16) -> HttpGitHub {
    api_answering_with(status, "")
}

fn api_answering_with(status: u16, body: &'static str) -> HttpGitHub {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let api = format!("http://{}", listener.local_addr().expect("addr"));
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            while reader.read_line(&mut line).is_ok_and(|n| n > 0) && line != "\r\n" {
                line.clear();
            }
            let mut stream = &stream;
            stream
                    .write_all(
                        format!(
                            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        )
                        .as_bytes(),
                    )
                    .ok();
        }
    });
    HttpGitHub::new(api, "test-token".to_owned(), Duration::from_secs(5))
}

#[test]
fn server_errors_and_rate_limits_are_transient_and_other_statuses_are_not() {
    for status in [500, 502, 503, 504, 429] {
        let api = api_answering(status);
        assert!(
            api.get("/x").expect_err("failure").is_transient(),
            "GET {status}"
        );
        assert!(
            api.post("/x", "{}").expect_err("failure").is_transient(),
            "POST {status}"
        );
    }
    for status in [400, 401, 403, 404, 410, 422] {
        let api = api_answering(status);
        assert!(
            !api.get("/x").expect_err("failure").is_transient(),
            "GET {status}"
        );
        assert!(
            !api.post("/x", "{}").expect_err("failure").is_transient(),
            "POST {status}"
        );
    }
}

#[test]
fn a_secondary_rate_limit_answer_is_transient_and_a_plain_403_is_not() {
    let limited = api_answering_with(
        403,
        r#"{"message":"You have exceeded a secondary rate limit."}"#,
    );
    assert!(limited.get("/x").expect_err("failure").is_transient());
    let denied = api_answering_with(403, r#"{"message":"Resource not accessible"}"#);
    assert!(!denied.get("/x").expect_err("failure").is_transient());
}

#[test]
fn a_dropped_connection_is_transient() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("addr");
    thread::spawn(move || listener.incoming().for_each(drop));
    let api = HttpGitHub::new(
        format!("http://{address}"),
        "test-token".to_owned(),
        Duration::from_secs(5),
    );
    let error = api.get("/x").expect_err("failure");
    assert!(error.is_transient(), "{error}");
}

#[test]
fn a_connection_that_breaks_inside_the_body_is_transient() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
    let address = listener.local_addr().expect("addr");
    thread::spawn(move || {
        for stream in listener.incoming() {
            let mut stream = stream.expect("stream");
            let mut request = [0_u8; 1024];
            let _ = stream.read(&mut request).expect("request");
            stream
                .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\n{\"total_count\":")
                .expect("answer");
        }
    });
    let api = HttpGitHub::new(
        format!("http://{address}"),
        "test-token".to_owned(),
        Duration::from_secs(5),
    );
    let error = api.get("/x").expect_err("failure");
    assert!(error.is_transient(), "{error}");
}

#[test]
fn actions_artifact_uses_api_media_type_and_does_not_forward_credentials() {
    let storage = TcpListener::bind("127.0.0.1:0").expect("storage");
    let storage_address = storage.local_addr().expect("storage address");
    let storage_thread = thread::spawn(move || {
        let (mut stream, _) = storage.accept().expect("storage request");
        let request = request_headers(&stream);
        assert!(
            !request.to_ascii_lowercase().contains("authorization:"),
            "{request}"
        );
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 7\r\nConnection: close\r\n\r\narchive")
            .expect("storage response");
    });
    let api = TcpListener::bind("127.0.0.1:0").expect("API");
    let api_address = api.local_addr().expect("API address");
    let api_thread = thread::spawn(move || {
        let (mut stream, _) = api.accept().expect("API request");
        let request = request_headers(&stream).to_ascii_lowercase();
        assert!(
            request.contains("accept: application/vnd.github+json"),
            "{request}"
        );
        assert!(
            request.contains("authorization: bearer test-token"),
            "{request}"
        );
        write!(stream, "HTTP/1.1 302 Found\r\nLocation: http://{storage_address}/archive\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").expect("redirect");
    });
    let github = HttpGitHub::new(
        format!("http://{api_address}"),
        "test-token".into(),
        Duration::from_secs(5),
    );
    let scratch = std::env::temp_dir().join(crate::io::handoff::unique(".velnor-artifact"));
    let mut file = crate::io::ranged::unlinked(&scratch).expect("scratch");
    github
        .download(
            "/actions/artifacts/1/zip",
            "application/vnd.github+json",
            1024,
            Duration::from_secs(5),
            &file,
        )
        .expect("download");
    let mut body = String::new();
    file.read_to_string(&mut body).expect("body");
    assert_eq!(body, "archive");
    api_thread.join().expect("API thread");
    storage_thread.join().expect("storage thread");
}

fn request_headers(stream: &std::net::TcpStream) -> String {
    let mut reader = BufReader::new(stream);
    let mut request = String::new();
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).expect("request header");
        if line == "\r\n" || line.is_empty() {
            break;
        }
        request.push_str(&line);
    }
    request
}

#[test]
fn release_assets_keep_the_binary_media_type() {
    let listener = TcpListener::bind("127.0.0.1:0").expect("API");
    let address = listener.local_addr().expect("API address");
    let server = thread::spawn(move || {
        let (mut stream, _) = listener.accept().expect("request");
        let request = request_headers(&stream).to_ascii_lowercase();
        assert!(
            request.contains("accept: application/octet-stream"),
            "{request}"
        );
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nConnection: close\r\n\r\nx")
            .expect("response");
    });
    let github = HttpGitHub::new(
        format!("http://{address}"),
        "test-token".into(),
        Duration::from_secs(5),
    );
    let mut body = String::new();
    github
        .open_asset("/releases/assets/1")
        .expect("download")
        .read_to_string(&mut body)
        .expect("body");
    assert_eq!(body, "x");
    server.join().expect("server");
}

#[test]
fn release_record_clients_do_not_print_their_token_in_debug_output() {
    let client = HttpGitHub::new(
        "http://127.0.0.1:9".to_owned(),
        "ghs_canary".to_owned(),
        Duration::from_secs(5),
    );
    let artifacts = ArtifactApi::new(
        "http://127.0.0.1:9".to_owned(),
        "ghs_canary".to_owned(),
        Bound::DEFAULT,
    );
    for shown in [
        format!("{client:?}"),
        format!("{client:#?}"),
        format!("{artifacts:?}"),
        format!("{artifacts:#?}"),
    ] {
        assert!(!shown.contains("ghs_canary"), "{shown}");
    }
}

#[test]
fn open_download_requires_success_and_redacts_all_secrets() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let address = listener
        .local_addr()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let body_text = "denied ghs_secret_tok and encoded_secret";
    let server = thread::spawn(move || {
        for status in ["302 Found", "500 Error", "500 Error"] {
            if let Ok((mut stream, _)) = listener.accept() {
                let _ = request_headers(&stream);
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\nRetry-After: ghs_secret_tok\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body_text}",
                    body_text.len()
                );
            }
        }
    });
    let client = HttpGitHub::new(
        format!("http://{address}"),
        "ghs_secret_tok".to_owned(),
        Duration::from_secs(5),
    )
    .with_redactions(vec!["encoded_secret".to_owned()]);
    let redirect_err = client
        .open_asset("/releases/assets/1")
        .err()
        .unwrap_or_else(|| unreachable!("302 without Location must fail"));
    let asset_err = client
        .open_asset("/releases/assets/2")
        .err()
        .unwrap_or_else(|| unreachable!("500 must fail"));
    let body_err = client
        .get("/x")
        .err()
        .unwrap_or_else(|| unreachable!("500 must fail"));
    for err in [redirect_err, asset_err, body_err] {
        let rendered = err.to_string();
        assert!(!rendered.contains("ghs_secret_tok"), "{rendered}");
        assert!(!rendered.contains("encoded_secret"), "{rendered}");
    }
    server.join().unwrap_or_else(|_| unreachable!("server"));
}

#[test]
fn https_api_configures_https_only_while_loopback_http_allows_http() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let address = listener
        .local_addr()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let https = HttpGitHub::new(
        "https://github.example.test".to_owned(),
        "t".to_owned(),
        Duration::from_secs(5),
    );
    let refused = https
        .agent
        .get(&format!("http://{address}/redirect"))
        .call()
        .err()
        .unwrap_or_else(|| unreachable!("https_only agent must refuse plain http"));
    assert!(
        matches!(refused, ureq::Error::RequireHttpsOnly(_)),
        "{refused:?}"
    );
}
