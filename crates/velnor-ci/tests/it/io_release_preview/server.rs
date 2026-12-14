// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use serde_json::{Value, json};
use velnor_test_support::ScratchDir;

use crate::support::fresh_dir;

pub(crate) const TOKEN: &str = "preview-secret-token";
pub(crate) const GH_VERSION: &str = "2.104.0";
pub(crate) const COMMIT: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
pub(crate) const HEAD_OTHER: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
pub(crate) const OLD_COMMIT: &str = "cccccccccccccccccccccccccccccccccccccccc";
pub(crate) const THIRD_COMMIT: &str = "dddddddddddddddddddddddddddddddddddddddd";

#[derive(Debug, Clone)]
pub(crate) struct RecordedRequest {
    pub(crate) method: String,
    pub(crate) target: String,
    pub(crate) authorization: Option<String>,
    pub(crate) accept: Option<String>,
    pub(crate) api_version: Option<String>,
    pub(crate) body: String,
}

#[derive(Debug, Clone)]
pub(crate) struct MockReply {
    pub(crate) status: u16,
    pub(crate) headers: Vec<(String, String)>,
    pub(crate) body: Vec<u8>,
}

impl MockReply {
    pub(crate) fn json(status: u16, value: &Value) -> Self {
        Self {
            status,
            headers: vec![("content-type".to_owned(), "application/json".to_owned())],
            body: value.to_string().into_bytes(),
        }
    }

    pub(crate) fn raw(status: u16, headers: Vec<(String, String)>, body: Vec<u8>) -> Self {
        Self {
            status,
            headers,
            body,
        }
    }

    pub(crate) fn redirect(location: &str) -> Self {
        Self {
            status: 302,
            headers: vec![("location".to_owned(), location.to_owned())],
            body: Vec::new(),
        }
    }
}

type RouteQueues = Arc<Mutex<BTreeMap<(String, String), VecDeque<MockReply>>>>;
type StickyRoutes = Arc<Mutex<BTreeMap<(String, String), MockReply>>>;

pub(crate) struct PreviewServer {
    api: String,
    sticky: StickyRoutes,
    queues: RouteQueues,
    requests: Arc<Mutex<Vec<RecordedRequest>>>,
}

impl PreviewServer {
    pub(crate) fn new(require_auth: bool) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
        let addr = listener
            .local_addr()
            .unwrap_or_else(|e| unreachable!("{e}"));
        let sticky = Arc::new(Mutex::new(BTreeMap::new()));
        let queues = Arc::new(Mutex::new(BTreeMap::new()));
        let requests = Arc::new(Mutex::new(Vec::new()));
        let sticky_bg = Arc::clone(&sticky);
        let queues_bg = Arc::clone(&queues);
        let requests_bg = Arc::clone(&requests);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                handle_connection(&stream, require_auth, &sticky_bg, &queues_bg, &requests_bg);
            }
        });
        Self {
            api: format!("http://{addr}"),
            sticky,
            queues,
            requests,
        }
    }

    pub(crate) fn api(&self) -> &str {
        &self.api
    }

    pub(crate) fn sticky(&self, method: &str, target: &str, reply: MockReply) {
        self.sticky
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert((method.to_owned(), target.to_owned()), reply);
    }

    pub(crate) fn push(&self, method: &str, target: &str, reply: MockReply) {
        self.queues
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry((method.to_owned(), target.to_owned()))
            .or_default()
            .push_back(reply);
    }

    pub(crate) fn requests(&self) -> Vec<RecordedRequest> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn mutating_requests(&self) -> Vec<RecordedRequest> {
        self.requests()
            .into_iter()
            .filter(|req| matches!(req.method.as_str(), "POST" | "PATCH" | "DELETE"))
            .collect()
    }
}

fn handle_connection(
    mut stream: &TcpStream,
    require_auth: bool,
    sticky: &Mutex<BTreeMap<(String, String), MockReply>>,
    queues: &Mutex<BTreeMap<(String, String), VecDeque<MockReply>>>,
    requests: &Mutex<Vec<RecordedRequest>>,
) {
    let Some(req) = read_request(stream) else {
        return;
    };
    let reply = select_reply(&req, require_auth, sticky, queues);
    requests
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(req);
    let reason = match reply.status {
        200 => "OK",
        201 => "Created",
        204 => "No Content",
        302 => "Found",
        400 => "Bad Request",
        401 => "Unauthorized",
        404 => "Not Found",
        500 => "Internal Server Error",
        _ => "Status",
    };
    let mut head = format!("HTTP/1.1 {} {reason}\r\n", reply.status);
    for (name, value) in &reply.headers {
        let _ = write!(head, "{name}: {value}\r\n");
    }
    let _ = write!(
        head,
        "content-length: {}\r\nconnection: close\r\n\r\n",
        reply.body.len()
    );
    stream.write_all(head.as_bytes()).ok();
    stream.write_all(&reply.body).ok();
    stream.flush().ok();
}

fn select_reply(
    req: &RecordedRequest,
    require_auth: bool,
    sticky: &Mutex<BTreeMap<(String, String), MockReply>>,
    queues: &Mutex<BTreeMap<(String, String), VecDeque<MockReply>>>,
) -> MockReply {
    if require_auth {
        if req.authorization.as_deref() != Some(&format!("Bearer {TOKEN}")) {
            return MockReply::json(401, &json!({"message": "Bad credentials"}));
        }
        if req.api_version.as_deref() != Some("2022-11-28") {
            return MockReply::json(400, &json!({"message": "missing X-GitHub-Api-Version"}));
        }
    }
    let key = (req.method.clone(), req.target.clone());
    if let Some(reply) = queues
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_mut(&key)
        .and_then(VecDeque::pop_front)
    {
        return reply;
    }
    sticky
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&key)
        .cloned()
        .unwrap_or_else(|| MockReply::json(404, &json!({"message": "Not Found"})))
}

fn read_request(stream: &TcpStream) -> Option<RecordedRequest> {
    let mut reader = BufReader::new(stream);
    let mut line = String::new();
    if reader.read_line(&mut line).ok()? == 0 {
        return None;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next()?.to_owned();
    let target = parts.next()?.to_owned();
    let mut headers = BTreeMap::new();
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((key, value)) = header.split_once(':') {
            headers.insert(key.trim().to_ascii_lowercase(), value.trim().to_owned());
        }
    }
    let len = headers
        .get("content-length")
        .and_then(|v| v.parse().ok())
        .unwrap_or(0);
    let mut body = vec![0_u8; len];
    reader.read_exact(&mut body).ok()?;
    Some(RecordedRequest {
        method,
        target,
        authorization: headers.get("authorization").cloned(),
        accept: headers.get("accept").cloned(),
        api_version: headers.get("x-github-api-version").cloned(),
        body: String::from_utf8_lossy(&body).into_owned(),
    })
}

pub(crate) struct RunOutcome {
    pub(crate) success: bool,
    pub(crate) code: Option<i32>,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
    pub(crate) github_output: String,
}

pub(crate) fn run_ci(
    cwd: &Path,
    path_env: &str,
    env: &[(&str, &str)],
    args: &[&str],
) -> RunOutcome {
    let home = fresh_dir("velnor-ci-preview-env", "run");
    let output_path = home.join("github_output");
    fs::write(&output_path, "").unwrap_or_else(|e| unreachable!("{e}"));
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .env_clear()
        .env("PATH", path_env)
        .env("HOME", home.path())
        .env("TMPDIR", home.path())
        .env("GITHUB_OUTPUT", &output_path)
        .current_dir(cwd)
        .args(args);
    for (key, value) in env {
        command.env(key, value);
    }
    let output = command.output().unwrap_or_else(|e| unreachable!("{e}"));
    let github_output = fs::read_to_string(&output_path).unwrap_or_default();
    RunOutcome {
        success: output.status.success(),
        code: output.status.code(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
        github_output,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShimCall {
    pub(crate) args: Vec<String>,
    pub(crate) gh_token: String,
    pub(crate) github_token: String,
    pub(crate) gh_host: String,
    pub(crate) gh_config_dir: String,
    pub(crate) gh_enterprise_token: String,
    pub(crate) mise_config: String,
}

pub(crate) fn setup_mise_shim(label: &str) -> (ScratchDir, String, PathBuf) {
    setup_mise_shim_with(label, false, false)
}

pub(crate) fn setup_mise_shim_with(
    label: &str,
    fail: bool,
    print_token: bool,
) -> (ScratchDir, String, PathBuf) {
    let dir = fresh_dir("velnor-ci-preview-shim", label);
    let log = dir.join("shim.log");
    let bin = dir.join("mise");
    let quoted_log = log.to_string_lossy().replace('\'', "'\\''");
    let fail_block = if fail {
        if print_token {
            "printf 'denied for token %s\\n' \"$GH_TOKEN\" >&2\nexit 1\n"
        } else {
            "printf 'attestation mismatch\\n' >&2\nexit 1\n"
        }
    } else {
        "exit 0\n"
    };
    let script = format!(
        "#!/bin/sh\n{{\n  printf 'call\\n'\n  for argument in \"$@\"; do printf 'arg:%s\\n' \"$argument\"; done\n  printf 'gh_token:%s\\n' \"${{GH_TOKEN-unset}}\"\n  printf 'github_token:%s\\n' \"${{GITHUB_TOKEN-unset}}\"\n  printf 'gh_host:%s\\n' \"${{GH_HOST-unset}}\"\n  printf 'gh_config_dir:%s\\n' \"${{GH_CONFIG_DIR-unset}}\"\n  printf 'gh_enterprise_token:%s\\n' \"${{GH_ENTERPRISE_TOKEN-unset}}\"\n  printf 'mise_config:%s\\n' \"${{MISE_CONFIG_FILE-unset}}\"\n}} >> '{quoted_log}'\n{fail_block}"
    );
    fs::write(&bin, script).unwrap_or_else(|e| unreachable!("{e}"));
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let path_env = format!("{}:/usr/bin:/bin", dir.path().display());
    (dir, path_env, log)
}

pub(crate) fn parse_shim_calls(log: &Path) -> Vec<ShimCall> {
    let text = fs::read_to_string(log).unwrap_or_else(|e| unreachable!("{e}"));
    let mut calls = Vec::new();
    let mut current: Option<ShimCall> = None;
    for line in text.lines() {
        if line == "call" {
            if let Some(call) = current.take() {
                calls.push(call);
            }
            current = Some(ShimCall {
                args: Vec::new(),
                gh_token: String::new(),
                github_token: String::new(),
                gh_host: String::new(),
                gh_config_dir: String::new(),
                gh_enterprise_token: String::new(),
                mise_config: String::new(),
            });
        } else if let Some(call) = current.as_mut() {
            if let Some(arg) = line.strip_prefix("arg:") {
                call.args.push(arg.to_owned());
            } else if let Some(value) = line.strip_prefix("gh_token:") {
                value.clone_into(&mut call.gh_token);
            } else if let Some(value) = line.strip_prefix("github_token:") {
                value.clone_into(&mut call.github_token);
            } else if let Some(value) = line.strip_prefix("gh_host:") {
                value.clone_into(&mut call.gh_host);
            } else if let Some(value) = line.strip_prefix("gh_config_dir:") {
                value.clone_into(&mut call.gh_config_dir);
            } else if let Some(value) = line.strip_prefix("gh_enterprise_token:") {
                value.clone_into(&mut call.gh_enterprise_token);
            } else if let Some(value) = line.strip_prefix("mise_config:") {
                value.clone_into(&mut call.mise_config);
            }
        }
    }
    if let Some(call) = current {
        calls.push(call);
    }
    calls
}

#[expect(clippy::too_many_arguments, reason = "test fixture release builder")]
pub(crate) fn release_json(
    id: u64,
    tag: &str,
    name: &str,
    draft: bool,
    prerelease: bool,
    created_at: &str,
    published_at: Option<&str>,
    author: (&str, &str),
) -> Value {
    json!({
        "id": id,
        "tag_name": tag,
        "name": name,
        "draft": draft,
        "prerelease": prerelease,
        "created_at": created_at,
        "published_at": published_at,
        "author": {"login": author.0, "type": author.1},
    })
}
