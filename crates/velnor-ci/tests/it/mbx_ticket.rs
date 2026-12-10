// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::io::Repo;

type TestResult = Result<(), Box<dyn Error>>;

const TOKEN: &str = "mbx-credential-0123456789abcdef";
const GRANTED: &str = r#"{"token":"mbx-credential-0123456789abcdef","mode":"read-only","namespace":"4242","expires_at":"2026-12-10T12:00:00Z"}"#;

struct Seen {
    line: String,
    authorization: String,
    body: String,
}

struct Server {
    url: String,
    seen: Arc<Mutex<Vec<Seen>>>,
}

fn serve(status: u16, answer: &str) -> Result<Server, Box<dyn Error>> {
    let answer = answer.to_owned();
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", listener.local_addr()?);
    let seen = Arc::new(Mutex::new(Vec::new()));
    let record = Arc::clone(&seen);
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            reader.read_line(&mut line).ok();
            let (mut authorization, mut length) = (String::new(), 0);
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).ok();
                let header = header.trim_end();
                if header.is_empty() {
                    break;
                }
                let (name, value) = header.split_once(':').unwrap_or_default();
                match name.to_ascii_lowercase().as_str() {
                    "authorization" => value.trim().clone_into(&mut authorization),
                    "content-length" => length = value.trim().parse().unwrap_or(0),
                    _ => {}
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).ok();
            if let Ok(mut record) = record.lock() {
                record.push(Seen {
                    line: line.trim_end().to_owned(),
                    authorization,
                    body: String::from_utf8_lossy(&body).into_owned(),
                });
            }
            drop(stream.write_all(
                format!(
                    "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{answer}",
                    answer.len()
                )
                .as_bytes(),
            ));
        }
    });
    Ok(Server { url, seen })
}

fn nobody_listens() -> Result<String, Box<dyn Error>> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    let url = format!("http://{}", listener.local_addr()?);
    drop(listener);
    Ok(url)
}

fn ticket(age: u64) -> String {
    let issued = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs())
        - age;
    let part = |text: &str| URL_SAFE_NO_PAD.encode(text);
    format!(
        "{}.{}.{}",
        part(r#"{"alg":"RS256"}"#),
        part(&format!(r#"{{"iat":{issued},"aud":"mbx-cache"}}"#)),
        part("signature")
    )
}

struct Files {
    dir: Repo,
}

impl Files {
    fn new(name: &str) -> Self {
        Self {
            dir: Repo::empty(name),
        }
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.dir.root().join(name)).unwrap_or_default()
    }
}

fn run(files: &Files, arguments: &[&str], variables: &[(&str, &str)]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .env_clear()
        .args(arguments)
        .env("GITHUB_ENV", files.dir.root().join("env"))
        .env("GITHUB_OUTPUT", files.dir.root().join("output"))
        .envs(variables.iter().copied())
        .output()
        .unwrap_or_else(|e| unreachable!("velnor-ci: {e}"))
}

fn redeem(files: &Files, url: &str, ticket: &str) -> Output {
    run(
        files,
        &["mbx-redeem", "--url", url],
        &[("MBX_TICKET", ticket)],
    )
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

#[test]
fn the_request_body_is_exactly_the_ticket_and_no_github_token_is_sent() -> TestResult {
    let server = serve(200, GRANTED)?;
    let files = Files::new("mbx-redeem-body");
    let ticket = ticket(30);
    let output = run(
        &files,
        &["mbx-redeem", "--url", &server.url],
        &[
            ("MBX_TICKET", &ticket),
            ("GITHUB_TOKEN", "ghs_must_never_be_sent"),
        ],
    );
    assert!(output.status.success(), "{}", stdout(&output));
    let seen = server.seen.lock().map_err(|e| e.to_string())?;
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].line, "POST /v1/credentials HTTP/1.1");
    assert_eq!(seen[0].body, format!(r#"{{"ticket":"{ticket}"}}"#));
    assert_eq!(seen[0].authorization, "");
    Ok(())
}

#[test]
fn a_granted_credential_is_masked_before_it_is_exported() -> TestResult {
    let server = serve(200, GRANTED)?;
    let files = Files::new("mbx-redeem-granted");
    let output = redeem(&files, &server.url, &ticket(5));
    assert!(output.status.success());
    let log = stdout(&output);
    assert!(log.contains(&format!("::add-mask::{TOKEN}\n")), "{log}");
    assert_eq!(
        files.read("env"),
        format!(
            "MBX_REMOTE_URL={}\nMBX_REMOTE_NAMESPACE=4242\nMBX_REMOTE_TOKEN={TOKEN}\nMBX_REMOTE_MODE=read-only\n",
            server.url
        )
    );
    assert!(log.contains("the cache is read-only"), "{log}");
    Ok(())
}

#[test]
fn a_read_write_answer_is_exported_as_read_write() -> TestResult {
    let answer = GRANTED.replace("read-only", "read-write");
    let server = serve(200, &answer)?;
    let files = Files::new("mbx-redeem-write");
    assert!(redeem(&files, &server.url, &ticket(5)).status.success());
    assert!(files.read("env").contains("MBX_REMOTE_MODE=read-write\n"));
    Ok(())
}

#[test]
fn a_refusal_exits_zero_with_a_warning_and_exports_nothing() -> TestResult {
    for (status, code) in [
        (403, "run_mismatch"),
        (403, "ticket_stale"),
        (429, "rate_limited"),
        (500, "unrecognized"),
    ] {
        let server = serve(status, &format!(r#"{{"error":"{code}"}}"#))?;
        let files = Files::new("mbx-redeem-refused");
        let output = redeem(&files, &server.url, &ticket(5));
        assert!(output.status.success(), "{status} {code}");
        let log = stdout(&output);
        assert!(log.contains("::warning title=mbx cluster cache::"), "{log}");
        assert!(log.contains(&format!("({status} {code})")), "{log}");
        assert_eq!(files.read("env"), "", "{status} {code}");
        assert!(!log.contains("::add-mask::"), "{log}");
    }
    Ok(())
}

#[test]
fn a_garbled_answer_and_an_unreachable_server_exit_zero_with_a_warning() -> TestResult {
    let garbled = serve(200, "not json")?;
    let down = nobody_listens()?;
    for url in [garbled.url, down] {
        let files = Files::new("mbx-redeem-broken");
        let output = redeem(&files, &url, &ticket(5));
        assert!(output.status.success(), "{url}");
        assert!(stdout(&output).contains("::warning "), "{url}");
        assert_eq!(files.read("env"), "", "{url}");
    }
    let empty = serve(200, r#"{"token":"","mode":"read-only","namespace":"4242"}"#)?;
    let files = Files::new("mbx-redeem-empty-token");
    assert!(redeem(&files, &empty.url, &ticket(5)).status.success());
    assert_eq!(files.read("env"), "");
    Ok(())
}

#[test]
fn an_empty_ticket_makes_no_request() -> TestResult {
    let server = serve(200, GRANTED)?;
    let files = Files::new("mbx-redeem-empty");
    let output = redeem(&files, &server.url, "");
    assert!(output.status.success());
    assert!(stdout(&output).contains("::notice "));
    assert!(server.seen.lock().map_err(|e| e.to_string())?.is_empty());
    assert_eq!(files.read("env"), "");
    Ok(())
}

#[test]
fn the_age_of_the_ticket_is_printed_at_redeem() -> TestResult {
    let server = serve(403, r#"{"error":"ticket_stale"}"#)?;
    let files = Files::new("mbx-redeem-age");
    let log = stdout(&redeem(&files, &server.url, &ticket(600)));
    let age: u64 = log
        .split("the cache ticket is ")
        .nth(1)
        .and_then(|rest| rest.split(' ').next())
        .and_then(|number| number.parse().ok())
        .ok_or_else(|| format!("no age in {log}"))?;
    assert!((600..700).contains(&age), "{age}");
    Ok(())
}

#[test]
fn the_grant_writes_the_ticket_unmasked() -> TestResult {
    let server = serve(200, r#"{"count":1,"value":"aaa.bbb.ccc"}"#)?;
    let files = Files::new("mbx-grant-ok");
    let url = format!("{}/token?api-version=2.0", server.url);
    let output = run(
        &files,
        &["mbx-grant", "--audience", "mbx-cache"],
        &[
            ("ACTIONS_ID_TOKEN_REQUEST_URL", &url),
            ("ACTIONS_ID_TOKEN_REQUEST_TOKEN", "runtime"),
        ],
    );
    assert!(output.status.success(), "{}", stdout(&output));
    assert_eq!(files.read("output"), "ticket=aaa.bbb.ccc\n");
    assert!(!stdout(&output).contains("add-mask"));
    let seen = server.seen.lock().map_err(|e| e.to_string())?;
    assert_eq!(
        seen[0].line,
        "GET /token?api-version=2.0&audience=mbx-cache HTTP/1.1"
    );
    assert_eq!(seen[0].authorization, "Bearer runtime");
    Ok(())
}

#[test]
fn the_grant_without_oidc_or_on_failure_writes_an_empty_ticket_and_exits_zero() -> TestResult {
    let files = Files::new("mbx-grant-none");
    let output = run(&files, &["mbx-grant", "--audience", "mbx-cache"], &[]);
    assert!(output.status.success());
    assert_eq!(files.read("output"), "ticket=\n");
    assert!(stdout(&output).contains("::notice "));
    let server = serve(500, "")?;
    let files = Files::new("mbx-grant-failed");
    let output = run(
        &files,
        &["mbx-grant", "--audience", "mbx-cache"],
        &[
            (
                "ACTIONS_ID_TOKEN_REQUEST_URL",
                &format!("{}/token", server.url),
            ),
            ("ACTIONS_ID_TOKEN_REQUEST_TOKEN", "runtime"),
        ],
    );
    assert!(output.status.success());
    assert_eq!(files.read("output"), "ticket=\n");
    assert!(stdout(&output).contains("::warning "));
    Ok(())
}
