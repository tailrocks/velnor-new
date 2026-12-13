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
pub(crate) const OWN: u64 = 20;
pub(crate) const BASE: &str = "3333333333333333333333333333333333333333";
pub(crate) const PULL: u64 = 7;
pub(crate) const REPOSITORY: &str = "owner/repo";
pub(crate) const CARRY: &str = velnor_model::CARRY_VERDICT_STEP;

pub(crate) fn runs_route() -> String {
    "/repos/owner/repo/actions/workflows/ci.yml/runs".to_owned()
}

pub(crate) fn base_route() -> String {
    "/repos/owner/repo/git/ref/heads/main".to_owned()
}

pub(crate) fn base_tip(sha: &str) -> String {
    json!({"ref": "refs/heads/main", "object": {"sha": sha, "type": "commit"}}).to_string()
}

pub(crate) fn jobs_route(run: u64) -> String {
    format!("/repos/owner/repo/actions/runs/{run}/jobs")
}

pub(crate) fn started_at(minute: u64) -> String {
    format!("2026-12-05T10:{:02}:{:02}Z", minute / 60, minute % 60)
}

pub(crate) fn run(id: u64, status: &str) -> Value {
    json!({
        "id": id,
        "status": status,
        "event": "pull_request",
        "head_sha": HEAD,
        "run_attempt": 1,
        "run_started_at": started_at(id),
        "html_url": format!("https://github.com/owner/repo/actions/runs/{id}"),
        "pull_requests": [linked(PULL, BASE)],
        "head_repository": {"full_name": REPOSITORY},
    })
}

pub(crate) fn linked(number: u64, base: &str) -> Value {
    linked_in(number, base, REPOSITORY)
}

pub(crate) fn linked_in(number: u64, base: &str, repository: &str) -> Value {
    let (_, name) = repository.split_once('/').unwrap_or_default();
    json!({"number": number, "base": {"ref": "main", "sha": base, "repo": {
        "id": 1, "name": name, "url": format!("https://api.github.com/repos/{repository}")}}})
}

pub(crate) fn event_value(number: u64, head_repository: &str, base: &str) -> Value {
    json!({
        "action": "labeled",
        "pull_request": {
            "number": number,
            "head": {"sha": HEAD, "repo": {"full_name": head_repository}},
            "base": {"ref": "main", "sha": base, "repo": {"full_name": REPOSITORY}},
        },
    })
}

pub(crate) fn event(number: u64, head_repository: &str, base: &str) -> String {
    event_value(number, head_repository, base).to_string()
}

fn event_file(payload: &str) -> std::path::PathBuf {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let path = std::env::temp_dir().join(format!(
        "velnor-carry-event-{}-{}.json",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::SeqCst)
    ));
    std::fs::write(&path, payload).unwrap_or_else(|e| unreachable!("{e}"));
    path
}

pub(crate) fn with(mut value: Value, key: &str, new: Value) -> Value {
    value[key] = new;
    value
}

pub(crate) fn runs_of(total: usize, runs: &[Value]) -> String {
    json!({"total_count": total, "workflow_runs": runs}).to_string()
}

pub(crate) fn runs(runs: &[Value]) -> String {
    runs_of(runs.len(), runs)
}

pub(crate) fn job(name: &str, conclusion: Option<&str>, steps: &[(&str, Option<&str>)]) -> Value {
    let steps: Vec<Value> = steps
        .iter()
        .map(|(step, outcome)| json!({"name": step, "conclusion": outcome}))
        .collect();
    json!({
        "id": 9,
        "name": name,
        "conclusion": conclusion,
        "run_attempt": 1,
        "created_at": "2026-12-05T10:00:00Z",
        "steps": steps,
    })
}

pub(crate) fn jobs_of(total: usize, jobs: &[Value]) -> String {
    let jobs: Vec<Value> = jobs
        .iter()
        .cloned()
        .enumerate()
        .map(|(index, mut job)| {
            job["id"] = json!(index + 1);
            job
        })
        .collect();
    json!({"total_count": total, "jobs": jobs}).to_string()
}

pub(crate) fn jobs(jobs: &[Value]) -> String {
    jobs_of(jobs.len(), jobs)
}

pub(crate) fn real(required: Option<&str>) -> String {
    jobs(&[
        job("rust-plan", Some("success"), &[]),
        job("Required", required, &[(CARRY, Some("skipped"))]),
    ])
}

pub(crate) fn real_running(with_required: bool) -> String {
    if with_required {
        jobs(&[
            job("rust-plan", Some("success"), &[]),
            job("Required", None, &[(CARRY, None)]),
        ])
    } else {
        jobs(&[job("rust-plan", None, &[])])
    }
}

pub(crate) fn carry(required: Option<&str>, step: Option<&str>) -> String {
    jobs(&[
        job("rust-plan", Some("skipped"), &[]),
        job("rust-lint", Some("skipped"), &[]),
        job("Required", required, &[(CARRY, step)]),
    ])
}

pub(crate) fn alone(required: Option<&str>, step: Option<&str>) -> String {
    jobs(&[job("Required", required, &[(CARRY, step)])])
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

    pub(crate) fn calls(&self, route: &str) -> usize {
        self.requests
            .iter()
            .filter(|request| request.target.split('?').next() == Some(route))
            .count()
    }
}

pub(crate) fn carry_with(
    routes: Vec<(String, Vec<Response>)>,
    settings: &[(&str, &str)],
) -> Carried {
    carry_for(routes, &event(PULL, REPOSITORY, BASE), settings)
}

pub(crate) fn carry_for(
    mut routes: Vec<(String, Vec<Response>)>,
    payload: &str,
    settings: &[(&str, &str)],
) -> Carried {
    let event = event_file(payload);
    if routes.iter().all(|(path, _)| *path != base_route()) {
        routes.push((base_route(), vec![ok(base_tip(BASE))]));
    }
    let server = Server::start(routes).unwrap_or_else(|e| unreachable!("{e}"));
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["verdict", "carry"])
        .env("NO_PROXY", "127.0.0.1")
        .env("no_proxy", "127.0.0.1")
        .env("GITHUB_API_URL", format!("http://{}", server.address()))
        .env("GITHUB_TOKEN", TOKEN)
        .env("GITHUB_REPOSITORY", "owner/repo")
        .env(
            "GITHUB_WORKFLOW_REF",
            "owner/repo/.github/workflows/ci.yml@refs/pull/7/merge",
        )
        .env("GITHUB_RUN_ID", OWN.to_string())
        .env("GITHUB_EVENT_PATH", &event)
        .env("GITHUB_SHA", MERGE)
        .env("VELNOR_HEAD_SHA", HEAD)
        .env("VELNOR_REQUIRED_CHECK", "Required")
        .env("VELNOR_CARRY_POLL_SECONDS", "0")
        .env("VELNOR_CARRY_MAX_POLLS", "3")
        .envs(settings.iter().copied())
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    std::fs::remove_file(&event).ok();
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

pub(crate) fn scene_with(
    listings: Vec<String>,
    jobs: Vec<(u64, Vec<String>)>,
    settings: &[(&str, &str)],
) -> Carried {
    let mut routes = vec![(runs_route(), listings.into_iter().map(ok).collect())];
    routes.extend(
        jobs.into_iter()
            .map(|(id, bodies)| (jobs_route(id), bodies.into_iter().map(ok).collect())),
    );
    carry_with(routes, settings)
}

pub(crate) fn scene(listings: Vec<String>, jobs: Vec<(u64, Vec<String>)>) -> Carried {
    scene_with(listings, jobs, &[])
}

pub(crate) fn one(id: u64, body: String) -> (u64, Vec<String>) {
    (id, vec![body])
}
