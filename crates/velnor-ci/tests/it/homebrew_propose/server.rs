// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use serde_json::{Value, json};

use super::harness::{BOT_LOGIN, TAP_REPO};
use super::server_graphql::handle_graphql;

#[derive(Debug, Clone)]
pub(super) struct RecordedRequest {
    pub(super) method: String,
    pub(super) path: String,
    pub(super) authorization: Option<String>,
    pub(super) body: String,
}

#[derive(Debug, Clone)]
pub(super) struct PullRecord {
    pub(super) number: u64,
    pub(super) id: String,
    pub(super) title: String,
    pub(super) body: Option<String>,
    pub(super) user_login: String,
    pub(super) head_ref: String,
    pub(super) head_sha: String,
    pub(super) head_repo: String,
    pub(super) base_ref: String,
    pub(super) merge_state_status: String,
    pub(super) auto_merge: Option<(String, Option<String>, Option<String>)>,
}

pub(super) fn bare_ref_sha(bare_repo: &Path, ref_name: &str) -> Option<String> {
    let out = Command::new("git")
        .arg(format!("--git-dir={}", bare_repo.display()))
        .args(["rev-parse", "--verify", "--quiet", ref_name])
        .output()
        .ok()?;
    if out.status.success() {
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    } else {
        None
    }
}

impl PullRecord {
    pub(super) fn rest_json(&self) -> Value {
        json!({
            "number": self.number,
            "title": self.title,
            "body": self.body,
            "user": {"login": self.user_login},
            "head": {
                "ref": self.head_ref,
                "sha": self.head_sha,
                "repo": {"full_name": self.head_repo}
            },
            "base": {"ref": self.base_ref}
        })
    }

    pub(super) fn graphql_json(
        &self,
        bare_repo: &Path,
        oid_override: Option<String>,
        status_override: Option<&str>,
    ) -> Value {
        let head_sha = oid_override
            .or_else(|| bare_ref_sha(bare_repo, &format!("refs/heads/{}", self.head_ref)))
            .unwrap_or_else(|| self.head_sha.clone());
        let merge_status = status_override.unwrap_or(&self.merge_state_status);
        let auto_merge = self.auto_merge.as_ref().map(|(method, headline, body)| {
            json!({
                "mergeMethod": method,
                "commitHeadline": headline,
                "commitBody": body
            })
        });
        json!({
            "id": self.id,
            "headRefOid": head_sha,
            "mergeStateStatus": merge_status,
            "autoMergeRequest": auto_merge
        })
    }
}

pub(super) struct MockState {
    pub(super) requests: Vec<RecordedRequest>,
    pub(super) pulls: Vec<PullRecord>,
    pub(super) next_pull_number: u64,
    pub(super) default_branch: String,
    pub(super) fail_post_pull_body: Option<String>,
    pub(super) flip_clean_on_enable_error: bool,
    pub(super) merged_pull_numbers: Vec<u64>,
    pub(super) lag_stale_oid: Option<(String, usize)>,
    pub(super) lag_unknown_polls: usize,
    pub(super) redirect_target: Option<String>,
    pub(super) unmerged_direct_merge: bool,
}

impl MockState {
    fn new() -> Self {
        Self {
            requests: Vec::new(),
            pulls: Vec::new(),
            next_pull_number: 10,
            default_branch: "main".to_owned(),
            fail_post_pull_body: None,
            flip_clean_on_enable_error: false,
            merged_pull_numbers: Vec::new(),
            lag_stale_oid: None,
            lag_unknown_polls: 0,
            redirect_target: None,
            unmerged_direct_merge: false,
        }
    }
}

pub(super) struct MockServer {
    pub(super) api: String,
    pub(super) state: Arc<Mutex<MockState>>,
}

impl MockServer {
    pub(super) fn start(bare_repo: PathBuf) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
        let addr = listener
            .local_addr()
            .unwrap_or_else(|e| unreachable!("{e}"));
        let state = Arc::new(Mutex::new(MockState::new()));
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                handle_http(stream, &shared, &bare_repo);
            }
        });
        Self {
            api: format!("http://127.0.0.1:{}", addr.port()),
            state,
        }
    }

    pub(super) fn requests(&self) -> Vec<RecordedRequest> {
        self.state
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .requests
            .clone()
    }
}

fn read_http_request(mut stream: &std::net::TcpStream) -> (String, String, Option<String>, String) {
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
    for line in head.lines().skip(1) {
        if let Some((k, v)) = line.split_once(':')
            && k.eq_ignore_ascii_case("authorization")
        {
            authorization = Some(v.trim().to_owned());
        }
    }
    let mut parts = head.lines().next().unwrap_or_default().split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();
    let body_slice = &buffer[end..buffer.len().min(end + content_length)];
    let body = String::from_utf8_lossy(body_slice).into_owned();
    (method, path, authorization, body)
}

fn send_http(
    mut stream: std::net::TcpStream,
    status: u16,
    extra_header: Option<(&str, &str)>,
    body: &str,
) {
    let reason = match status {
        200 => "OK",
        201 => "Created",
        302 => "Found",
        500 => "Internal Server Error",
        _ => "Not Found",
    };
    let header_line = extra_header.map_or_else(String::new, |(k, v)| format!("{k}: {v}\r\n"));
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n{header_line}content-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body.as_bytes());
}

fn filter_head_branch(path: &str) -> Option<String> {
    let (_, query) = path.split_once('?')?;
    for pair in query.split('&') {
        if let Some(raw) = pair.strip_prefix("head=") {
            let decoded = raw.replace("%3A", ":").replace("%2F", "/");
            if let Some((_, branch)) = decoded.split_once(':') {
                return Some(branch.to_owned());
            }
        }
    }
    None
}

fn handle_http(stream: std::net::TcpStream, shared: &Arc<Mutex<MockState>>, bare_repo: &Path) {
    let (method, path, authorization, body) = read_http_request(&stream);
    let (status, extra, payload) =
        dispatch_http(shared, bare_repo, &method, &path, authorization, &body);
    let header = extra.as_ref().map(|(k, v)| (*k, v.as_str()));
    send_http(stream, status, header, &payload);
}

fn dispatch_http(
    shared: &Arc<Mutex<MockState>>,
    bare_repo: &Path,
    method: &str,
    path: &str,
    authorization: Option<String>,
    body: &str,
) -> (u16, Option<(&'static str, String)>, String) {
    let mut state = shared.lock().unwrap_or_else(PoisonError::into_inner);
    state.requests.push(RecordedRequest {
        method: method.to_owned(),
        path: path.to_owned(),
        authorization,
        body: body.to_owned(),
    });
    if let Some(target) = state.redirect_target.clone() {
        return (302, Some(("Location", target)), "{}".to_owned());
    }
    if method == "GET" && path == "/users/acme-tap-bot%5Bbot%5D" {
        return (
            200,
            None,
            json!({"id": 123_456, "login": BOT_LOGIN, "type": "Bot"}).to_string(),
        );
    }
    if method == "GET" && path == format!("/repos/{TAP_REPO}") {
        return (
            200,
            None,
            json!({"id": 1, "default_branch": state.default_branch}).to_string(),
        );
    }
    if method == "GET" && path.starts_with(&format!("/repos/{TAP_REPO}/pulls?")) {
        let wanted_head = filter_head_branch(path);
        let pulls: Vec<Value> = state
            .pulls
            .iter()
            .filter(|p| wanted_head.as_ref().is_none_or(|h| &p.head_ref == h))
            .map(PullRecord::rest_json)
            .collect();
        return (200, None, Value::Array(pulls).to_string());
    }
    if method == "POST" && path == format!("/repos/{TAP_REPO}/pulls") {
        return handle_create_pull(&mut state, bare_repo, body);
    }
    if method == "PATCH" && path.starts_with(&format!("/repos/{TAP_REPO}/pulls/")) {
        let num: u64 = path
            .rsplit('/')
            .next()
            .unwrap_or_default()
            .parse()
            .unwrap_or(0);
        let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
        if let Some(pull) = state.pulls.iter_mut().find(|p| p.number == num) {
            if let Some(t) = parsed["title"].as_str() {
                t.clone_into(&mut pull.title);
            }
            if let Some(b) = parsed["body"].as_str() {
                pull.body = Some(b.to_owned());
            }
        }
        return (200, None, "{}".to_owned());
    }
    if method == "POST" && path == "/graphql" {
        let (code, text) = handle_graphql(&mut state, bare_repo, body);
        return (code, None, text);
    }
    (404, None, "{\"message\":\"Not Found\"}".to_owned())
}

fn handle_create_pull(
    state: &mut MockState,
    bare_repo: &Path,
    body: &str,
) -> (u16, Option<(&'static str, String)>, String) {
    if let Some(ref err_body) = state.fail_post_pull_body {
        return (500, None, err_body.clone());
    }
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let num = state.next_pull_number;
    state.next_pull_number += 1;
    let head_ref = parsed["head"].as_str().unwrap_or_default().to_owned();
    let sha = bare_ref_sha(bare_repo, &format!("refs/heads/{head_ref}"))
        .unwrap_or_else(|| "deadbeef".to_owned());
    state.pulls.push(PullRecord {
        number: num,
        id: format!("PR_{num}"),
        title: parsed["title"].as_str().unwrap_or_default().to_owned(),
        body: parsed["body"].as_str().map(str::to_owned),
        user_login: BOT_LOGIN.to_owned(),
        head_ref,
        head_sha: sha.clone(),
        head_repo: TAP_REPO.to_owned(),
        base_ref: parsed["base"].as_str().unwrap_or("main").to_owned(),
        merge_state_status: "BLOCKED".to_owned(),
        auto_merge: None,
    });
    (
        201,
        None,
        json!({"number": num, "head": {"sha": sha}}).to_string(),
    )
}
