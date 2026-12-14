// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use serde_json::json;

pub(super) const TOKEN: &str = "ghs_dispatch_test_secret_token_99";
pub(super) const TAP: &str = "acme/homebrew-tools";
pub(super) const WORKFLOW: &str = "update-formula.yml";

#[derive(Debug, Clone)]
pub(super) struct RecordedRequest {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) authorization: Option<String>,
    pub(super) api_version: Option<String>,
    pub(super) raw_headers: String,
    pub(super) body: String,
}

#[derive(Debug, Clone)]
pub(super) struct Reply {
    pub(super) status: u16,
    pub(super) headers: Vec<(String, String)>,
    pub(super) body: String,
}

impl Reply {
    pub(super) fn json(status: u16, body: impl Into<String>) -> Self {
        Self {
            status,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body: body.into(),
        }
    }

    pub(super) fn redirect(location: &str) -> Self {
        Self::redirect_status(302, location)
    }

    pub(super) fn redirect_status(status: u16, location: &str) -> Self {
        Self {
            status,
            headers: vec![
                ("location".to_owned(), location.to_owned()),
                ("content-type".to_owned(), "application/json".to_owned()),
            ],
            body: "{}".to_owned(),
        }
    }
}

pub(super) struct MockState {
    pub(super) requests: Vec<RecordedRequest>,
    pub(super) default_branch: String,
    pub(super) workflow_state: String,
    pub(super) repo_reply: Option<Reply>,
    pub(super) workflow_reply: Option<Reply>,
    pub(super) enable_reply: Option<Reply>,
    pub(super) dispatch_reply: Option<Reply>,
    pub(super) run_id: u64,
    pub(super) server_origin: String,
}

impl MockState {
    fn new() -> Self {
        Self {
            requests: Vec::new(),
            default_branch: "release/default".to_owned(),
            workflow_state: "active".to_owned(),
            repo_reply: None,
            workflow_reply: None,
            enable_reply: None,
            dispatch_reply: None,
            run_id: 987_654,
            server_origin: "https://github.com".to_owned(),
        }
    }
}

pub(super) struct MockServer {
    pub(super) api: String,
    pub(super) state: Arc<Mutex<MockState>>,
}

impl MockServer {
    pub(super) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
        let addr = listener
            .local_addr()
            .unwrap_or_else(|e| unreachable!("{e}"));
        let state = Arc::new(Mutex::new(MockState::new()));
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                handle_http(stream, &shared);
            }
        });
        Self {
            api: format!("http://127.0.0.1:{}", addr.port()),
            state,
        }
    }

    pub(super) fn with_state(&self, update: impl FnOnce(&mut MockState)) {
        let mut guard = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        update(&mut guard);
    }

    pub(super) fn requests(&self) -> Vec<RecordedRequest> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .requests
            .clone()
    }
}

fn read_http_request(mut stream: &TcpStream) -> RecordedRequest {
    let mut buffer = Vec::new();
    let mut chunk = [0_u8; 4096];
    let mut header_end = None;
    let mut content_length = 0_usize;
    while let Ok(n) = stream.read(&mut chunk) {
        if n == 0 {
            break;
        }
        buffer.extend_from_slice(&chunk[..n]);
        if header_end.is_none()
            && let Some(pos) = buffer.windows(4).position(|w| w == b"\r\n\r\n")
        {
            let end = pos + 4;
            header_end = Some(end);
            let head = String::from_utf8_lossy(&buffer[..pos]);
            for line in head.lines() {
                if let Some((k, v)) = line.split_once(':')
                    && k.eq_ignore_ascii_case("content-length")
                {
                    content_length = v.trim().parse().unwrap_or(0);
                }
            }
        }
        if let Some(end) = header_end
            && buffer.len() >= end + content_length
        {
            break;
        }
    }
    let end = header_end.unwrap_or(buffer.len());
    let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
    let mut authorization = None;
    let mut api_version = None;
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':') {
            if k.eq_ignore_ascii_case("authorization") {
                authorization = Some(v.trim().to_owned());
            } else if k.eq_ignore_ascii_case("x-github-api-version") {
                api_version = Some(v.trim().to_owned());
            }
        }
    }
    let mut parts = head.lines().next().unwrap_or_default().split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();
    let body_slice = &buffer[end..buffer.len().min(end + content_length)];
    let body = String::from_utf8_lossy(body_slice).into_owned();
    RecordedRequest {
        method,
        path,
        authorization,
        api_version,
        raw_headers: head,
        body,
    }
}

fn send_reply(mut stream: TcpStream, reply: &Reply) {
    let reason = match reply.status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        302 => "Found",
        307 => "Temporary Redirect",
        403 => "Forbidden",
        404 => "Not Found",
        410 => "Gone",
        422 => "Unprocessable Entity",
        _ => "Error",
    };
    let mut lines = vec![format!("HTTP/1.1 {} {reason}", reply.status)];
    for (k, v) in &reply.headers {
        lines.push(format!("{k}: {v}"));
    }
    if reply.status != 204 {
        lines.push(format!("content-length: {}", reply.body.len()));
    }
    lines.push("connection: close".to_owned());
    let head = format!("{}\r\n\r\n", lines.join("\r\n"));
    let _ = stream.write_all(head.as_bytes());
    if reply.status != 204 && !reply.body.is_empty() {
        let _ = stream.write_all(reply.body.as_bytes());
    }
}

fn handle_http(stream: TcpStream, shared: &Arc<Mutex<MockState>>) {
    let req = read_http_request(&stream);
    let reply = {
        let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
        let method = req.method.clone();
        let path = req.path.clone();
        state.requests.push(req);
        route_reply(&state, &method, &path)
    };
    send_reply(stream, &reply);
}

fn route_reply(state: &MockState, method: &str, path: &str) -> Reply {
    if method == "GET" && path == format!("/repos/{TAP}") {
        return state.repo_reply.clone().unwrap_or_else(|| {
            Reply::json(
                200,
                json!({"id": 123, "default_branch": state.default_branch}).to_string(),
            )
        });
    }
    if method == "GET" && path == format!("/repos/{TAP}/actions/workflows/{WORKFLOW}") {
        return state.workflow_reply.clone().unwrap_or_else(|| {
            Reply::json(
                200,
                json!({"id": 456, "state": state.workflow_state}).to_string(),
            )
        });
    }
    if method == "PUT" && path == format!("/repos/{TAP}/actions/workflows/{WORKFLOW}/enable") {
        return state.enable_reply.clone().unwrap_or_else(|| Reply {
            status: 204,
            headers: Vec::new(),
            body: String::new(),
        });
    }
    if method == "POST" && path == format!("/repos/{TAP}/actions/workflows/{WORKFLOW}/dispatches") {
        return state.dispatch_reply.clone().unwrap_or_else(|| {
            Reply::json(
                200,
                json!({
                    "workflow_run_id": state.run_id,
                    "run_url": format!("https://api.github.com/repos/{TAP}/actions/runs/{}", state.run_id),
                    "html_url": format!("{}/{TAP}/actions/runs/{}", state.server_origin, state.run_id),
                })
                .to_string(),
            )
        });
    }
    Reply::json(404, "{\"message\":\"Not Found\"}")
}

pub(super) fn base_command(api: &str, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .args(args)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", std::env::temp_dir())
        .env("TMPDIR", std::env::temp_dir())
        .env("GITHUB_TOKEN", TOKEN)
        .env("GITHUB_API_URL", api);
    command
}

pub(super) fn run_dispatch(
    api: &str,
    args: &[&str],
    env_overrides: &[(&str, &str)],
    remove_env: &[&str],
) -> Output {
    let mut full_args = vec!["homebrew", "dispatch"];
    full_args.extend_from_slice(args);
    let mut command = base_command(api, &full_args);
    for (k, v) in env_overrides {
        command.env(k, v);
    }
    for k in remove_env {
        command.env_remove(k);
    }
    command.output().unwrap_or_else(|e| unreachable!("{e}"))
}

pub(super) fn trap_listener(reply: Reply) -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let addr = listener
        .local_addr()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let hits = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&hits);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            counter.fetch_add(1, Ordering::SeqCst);
            let _ = read_http_request(&stream);
            send_reply(stream, &reply);
        }
    });
    (format!("http://127.0.0.1:{}", addr.port()), hits)
}

pub(super) fn holding_listener() -> (String, Arc<AtomicUsize>, Arc<Mutex<Vec<TcpStream>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let addr = listener
        .local_addr()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let accepts = Arc::new(AtomicUsize::new(0));
    let held = Arc::new(Mutex::new(Vec::new()));
    let count = Arc::clone(&accepts);
    let kept = Arc::clone(&held);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            count.fetch_add(1, Ordering::SeqCst);
            kept.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(stream);
        }
    });
    (format!("http://127.0.0.1:{}", addr.port()), accepts, held)
}
