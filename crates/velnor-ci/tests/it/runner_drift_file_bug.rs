// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use velnor_model::RUNNER_PROTOCOL_VERSION;

const TITLE: &str = "velnor-runner protocol behind actions/runner v9.9.9";

struct Row {
    number: u64,
    title: &'static str,
    state: &'static str,
    pull_request: bool,
}

fn open(number: u64, title: &'static str) -> Row {
    Row {
        number,
        title,
        state: "open",
        pull_request: false,
    }
}

struct Seen {
    method: String,
    path: String,
    body: String,
}

struct Exchange {
    output: Output,
    seen: Vec<Seen>,
}

impl Exchange {
    fn writes(&self) -> Vec<&Seen> {
        self.seen.iter().filter(|s| s.method != "GET").collect()
    }

    fn stdout(&self) -> String {
        String::from_utf8_lossy(&self.output.stdout).into_owned()
    }
}

fn query(path: &str, key: &str) -> Option<String> {
    let (_, text) = path.split_once('?')?;
    text.split('&')
        .find_map(|pair| pair.strip_prefix(key)?.strip_prefix('='))
        .map(str::to_owned)
}

fn answer(rows: &[Row], request: &Seen) -> (u16, String) {
    match request.method.as_str() {
        "GET" => {
            let state = query(&request.path, "state").unwrap_or_default();
            let number = |key: &str, fallback: usize| {
                query(&request.path, key)
                    .and_then(|text| text.parse::<usize>().ok())
                    .unwrap_or(fallback)
            };
            let per_page = number("per_page", 30);
            let page = number("page", 1);
            let listed: Vec<Value> = rows
                .iter()
                .filter(|row| state == "all" || row.state == state)
                .skip(per_page * (page - 1))
                .take(per_page)
                .map(|row| {
                    let mut issue =
                        json!({"number": row.number, "title": row.title, "state": row.state});
                    if row.pull_request {
                        issue["pull_request"] = json!({});
                    }
                    issue
                })
                .collect();
            (200, Value::Array(listed).to_string())
        }
        "POST" => (201, json!({"number": 900}).to_string()),
        _ => (200, "{}".to_owned()),
    }
}

fn serve(mut stream: TcpStream, rows: &[Row]) -> Seen {
    stream
        .set_nonblocking(false)
        .and_then(|()| stream.set_read_timeout(Some(Duration::from_secs(2))))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let mut raw = Vec::new();
    let mut chunk = [0_u8; 1024];
    let head_end = loop {
        if let Some(at) = raw.windows(4).position(|window| window == b"\r\n\r\n") {
            break at + 4;
        }
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break raw.len(),
            Ok(read) => raw.extend_from_slice(&chunk[..read]),
        }
    };
    let head = String::from_utf8_lossy(&raw[..head_end]).into_owned();
    let length = head
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")?
                .trim()
                .parse::<usize>()
                .ok()
        })
        .unwrap_or(0);
    while raw.len() < head_end + length {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(read) => raw.extend_from_slice(&chunk[..read]),
        }
    }
    let mut first = head.split_whitespace();
    let seen = Seen {
        method: first.next().unwrap_or_default().to_owned(),
        path: first.next().unwrap_or_default().to_owned(),
        body: String::from_utf8_lossy(&raw[head_end..]).into_owned(),
    };
    let (status, body) = answer(rows, &seen);
    let reply = format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(reply.as_bytes());
    seen
}

fn file_bug(args: &[&str], rows: Vec<Row>) -> Exchange {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    listener
        .set_nonblocking(true)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let url = format!(
        "http://{}",
        listener
            .local_addr()
            .unwrap_or_else(|e| unreachable!("{e}"))
    );
    let finished = Arc::new(AtomicBool::new(false));
    let stopped = Arc::clone(&finished);
    let log = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&log);
    let server = std::thread::spawn(move || {
        let deadline = Instant::now() + Duration::from_secs(20);
        while !stopped.load(Ordering::SeqCst) && Instant::now() < deadline {
            match listener.accept() {
                Ok((stream, _)) => {
                    let seen = serve(stream, &rows);
                    kept.lock()
                        .unwrap_or_else(|e| unreachable!("{e}"))
                        .push(seen);
                }
                Err(_) => std::thread::sleep(Duration::from_millis(10)),
            }
        }
    });
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command.arg("runner-drift").args(args);
    for proxy in [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        command.env_remove(proxy);
    }
    let output = command
        .env("NO_PROXY", "127.0.0.1")
        .env("GITHUB_TOKEN", "t")
        .env("GITHUB_API_URL", &url)
        .env("GITHUB_REPOSITORY", "o/r")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    finished.store(true, Ordering::SeqCst);
    server
        .join()
        .unwrap_or_else(|_| unreachable!("stub panicked"));
    let seen = std::mem::take(&mut *log.lock().unwrap_or_else(|e| unreachable!("{e}")));
    Exchange { output, seen }
}

fn behind(rows: Vec<Row>) -> Exchange {
    file_bug(&["--latest", "v9.9.9", "--file-bug"], rows)
}

fn sent(write: &Seen) -> Value {
    serde_json::from_str(&write.body).unwrap_or_else(|e| unreachable!("{e}: {}", write.body))
}

#[test]
fn a_behind_version_with_no_open_issue_creates_one_bug() {
    let run = behind(Vec::new());
    assert_eq!(run.output.status.code(), Some(0), "{:?}", run.output);
    let writes = run.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        (writes[0].method.as_str(), writes[0].path.as_str()),
        ("POST", "/repos/o/r/issues")
    );
    let body = sent(writes[0]);
    assert_eq!(body["title"], TITLE);
    assert_eq!(body["type"], "Bug");
    let text = body["body"].as_str().unwrap_or_default();
    assert!(text.contains(&format!(
        "protocol v{RUNNER_PROTOCOL_VERSION}, and v9.9.9 is the latest"
    )));
    assert!(text.contains(&format!("compare/v{RUNNER_PROTOCOL_VERSION}...v9.9.9")));
    assert!(run.stdout().ends_with("opened #900\n"), "{}", run.stdout());
}

#[test]
fn an_open_issue_with_the_exact_title_is_updated_and_nothing_is_created() {
    let mut pull = open(3, TITLE);
    pull.pull_request = true;
    let run = behind(vec![
        pull,
        open(4, "velnor-runner protocol behind actions/runner v9.9.8"),
        open(5, TITLE),
    ]);
    assert_eq!(run.output.status.code(), Some(0), "{:?}", run.output);
    let writes = run.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        (writes[0].method.as_str(), writes[0].path.as_str()),
        ("PATCH", "/repos/o/r/issues/5")
    );
    let body = sent(writes[0]);
    assert!(
        body["body"]
            .as_str()
            .unwrap_or_default()
            .contains("v9.9.9 is the latest release")
    );
    assert!(body.get("title").is_none() && body.get("type").is_none());
    assert!(run.stdout().ends_with("updated #5\n"), "{}", run.stdout());
}

#[test]
fn two_open_issues_with_the_title_update_the_oldest_only() {
    let run = behind(vec![open(9, TITLE), open(5, TITLE), open(7, TITLE)]);
    assert_eq!(run.output.status.code(), Some(0), "{:?}", run.output);
    let writes = run.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        (writes[0].method.as_str(), writes[0].path.as_str()),
        ("PATCH", "/repos/o/r/issues/5")
    );
}

#[test]
fn a_closed_issue_with_the_title_does_not_count_and_a_new_bug_is_created() {
    let mut closed = open(4, TITLE);
    closed.state = "closed";
    let run = behind(vec![closed]);
    assert_eq!(run.output.status.code(), Some(0), "{:?}", run.output);
    let writes = run.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        (writes[0].method.as_str(), writes[0].path.as_str()),
        ("POST", "/repos/o/r/issues")
    );
    assert!(run.stdout().ends_with("opened #900\n"), "{}", run.stdout());
}

#[test]
fn a_version_that_is_not_behind_makes_no_request_and_exits_0() {
    let run = file_bug(&["--latest", "v0.0.0", "--file-bug"], vec![open(5, TITLE)]);
    assert_eq!(run.output.status.code(), Some(0), "{:?}", run.output);
    assert!(
        run.seen.is_empty(),
        "{:?}",
        run.seen.iter().map(|s| &s.path).collect::<Vec<_>>()
    );
    assert_eq!(
        run.stdout(),
        format!("runner protocol current: {RUNNER_PROTOCOL_VERSION}\n")
    );
}

#[test]
fn a_match_on_the_second_page_of_open_issues_is_updated_not_duplicated() {
    let mut rows: Vec<Row> = (1..=150)
        .map(|number| open(number, "an unrelated open issue"))
        .collect();
    rows[119].title = TITLE;
    rows[139].title = TITLE;
    let run = behind(rows);
    assert_eq!(run.output.status.code(), Some(0), "{:?}", run.output);
    let writes = run.writes();
    assert_eq!(writes.len(), 1);
    assert_eq!(
        (writes[0].method.as_str(), writes[0].path.as_str()),
        ("PATCH", "/repos/o/r/issues/120")
    );
    assert!(run.stdout().ends_with("updated #120\n"), "{}", run.stdout());
}
