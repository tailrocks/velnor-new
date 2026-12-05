// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use serde_json::{Value, json};

#[derive(Clone, Debug)]
pub(crate) struct Request {
    pub(crate) method: String,
    pub(crate) target: String,
    pub(crate) authorization: Option<String>,
}

#[derive(Clone)]
pub(crate) struct Response {
    status: u16,
    body: String,
}

pub(crate) fn ok(body: String) -> Response {
    Response { status: 200, body }
}

pub(crate) fn status(status: u16, body: String) -> Response {
    Response { status, body }
}

pub(crate) struct Server {
    address: SocketAddr,
    requests: Arc<Mutex<Vec<Request>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

type Routes = BTreeMap<String, (Vec<Response>, usize)>;

impl Server {
    pub(crate) fn start(routes: Vec<(String, Vec<Response>)>) -> std::io::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let address = listener.local_addr()?;
        let requests = Arc::new(Mutex::new(Vec::new()));
        let stop = Arc::new(AtomicBool::new(false));
        let mut routes: Routes = routes
            .into_iter()
            .map(|(path, responses)| (path, (responses, 0)))
            .collect();
        let log = Arc::clone(&requests);
        let done = Arc::clone(&stop);
        let thread = thread::spawn(move || {
            for stream in listener.incoming() {
                if done.load(Ordering::SeqCst) {
                    break;
                }
                if let Ok(stream) = stream {
                    serve(stream, &mut routes, &log).ok();
                }
            }
        });
        Ok(Self {
            address,
            requests,
            stop,
            thread: Some(thread),
        })
    }

    pub(crate) fn address(&self) -> SocketAddr {
        self.address
    }

    pub(crate) fn requests(&self) -> Vec<Request> {
        self.requests
            .lock()
            .map_or_else(|_| Vec::new(), |served| served.clone())
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::SeqCst);
        TcpStream::connect(self.address).ok();
        if let Some(thread) = self.thread.take() {
            thread.join().ok();
        }
    }
}

fn serve(stream: TcpStream, routes: &mut Routes, log: &Mutex<Vec<Request>>) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    let mut authorization = None;
    let mut length = 0_usize;
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            let value = value.trim().to_owned();
            match name.to_ascii_lowercase().as_str() {
                "authorization" => authorization = Some(value),
                "content-length" => length = value.parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    let mut body = vec![0_u8; length];
    reader.read_exact(&mut body)?;
    let path = target.split('?').next().unwrap_or_default().to_owned();
    if let Ok(mut served) = log.lock() {
        served.push(Request {
            method: method.clone(),
            target,
            authorization,
        });
    }
    let answer = match routes.get_mut(&path) {
        Some((responses, count)) if method == "GET" && !responses.is_empty() => {
            let response = responses[(*count).min(responses.len() - 1)].clone();
            *count += 1;
            response
        }
        _ => status(404, "{\"message\":\"Not Found\"}".to_owned()),
    };
    let reason = match answer.status {
        200 => "OK",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Internal Server Error",
    };
    let mut stream = stream;
    write!(
        stream,
        "HTTP/1.1 {} {reason}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
        answer.status,
        answer.body.len(),
        answer.body
    )
}

pub(crate) const HEAD: &str = "8ccf66903c461cebc87cc16ebff86a5b94c48c73";
pub(crate) const MERGE: &str = "2222222222222222222222222222222222222222";
pub(crate) const TOKEN: &str = "fixture-token";
pub(crate) const OWN_RUN: u64 = 99;
pub(crate) const OWN_ID: u64 = 50;

pub(crate) fn route_of(sha: &str) -> String {
    format!("/repos/owner/repo/commits/{sha}/check-runs")
}

pub(crate) fn route() -> String {
    route_of(HEAD)
}

fn at(minute: u32) -> String {
    format!("2026-12-05T10:{minute:02}:00Z")
}

fn url(id: u64, run: u64) -> String {
    format!("https://github.com/owner/repo/actions/runs/{run}/job/{id}")
}

pub(crate) fn done(id: u64, run: u64, conclusion: &str, minute: u32) -> Value {
    json!({
        "id": id,
        "status": "completed",
        "conclusion": conclusion,
        "started_at": at(0),
        "completed_at": at(minute),
        "html_url": url(id, run),
        "app": {"slug": "github-actions"},
    })
}

pub(crate) fn pending(id: u64, run: u64, status: &str, started: Option<u32>) -> Value {
    json!({
        "id": id,
        "status": status,
        "conclusion": null,
        "started_at": started.map(at),
        "completed_at": null,
        "html_url": url(id, run),
        "app": {"slug": "github-actions"},
    })
}

pub(crate) fn own() -> Value {
    pending(OWN_ID, OWN_RUN, "in_progress", Some(20))
}

pub(crate) fn by(mut check: Value, slug: Option<&str>) -> Value {
    check["app"] = slug.map_or(Value::Null, |slug| json!({"slug": slug}));
    check
}

pub(crate) fn without_conclusion(mut check: Value) -> Value {
    check["conclusion"] = Value::Null;
    check
}

pub(crate) fn listing_of(total: usize, checks: &[Value]) -> String {
    json!({"total_count": total, "check_runs": checks}).to_string()
}

pub(crate) fn listing(checks: &[Value]) -> String {
    listing_of(checks.len(), checks)
}

pub(crate) struct Carried {
    pub(crate) code: Option<i32>,
    pub(crate) output: String,
    pub(crate) requests: Vec<Request>,
}

impl Carried {
    pub(crate) fn failed(&self) -> bool {
        self.code.is_some_and(|code| code != 0)
    }
}

pub(crate) fn carry_with(
    routes: Vec<(String, Vec<Response>)>,
    settings: &[(&str, &str)],
) -> Carried {
    let server = Server::start(routes).unwrap_or_else(|e| unreachable!("{e}"));
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["verdict", "carry"])
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env("GITHUB_API_URL", format!("http://{}", server.address()))
        .env("GITHUB_TOKEN", TOKEN)
        .env("GITHUB_REPOSITORY", "owner/repo")
        .env("GITHUB_RUN_ID", OWN_RUN.to_string())
        .env("GITHUB_SHA", MERGE)
        .env("VELNOR_HEAD_SHA", HEAD)
        .env("VELNOR_REQUIRED_CHECK", "Required")
        .env("VELNOR_CARRY_POLL_SECONDS", "0")
        .env("VELNOR_CARRY_MAX_POLLS", "3")
        .envs(settings.iter().copied())
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    Carried {
        code: output.status.code(),
        output: format!(
            "{}{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        ),
        requests: server.requests(),
    }
}

pub(crate) fn carry_listings(listings: Vec<String>, max_polls: u32) -> Carried {
    carry_with(
        vec![(route(), listings.into_iter().map(ok).collect())],
        &[("VELNOR_CARRY_MAX_POLLS", &max_polls.to_string())],
    )
}
