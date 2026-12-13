// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};

use super::world::{COMMIT, World, data, recorded_json};
use crate::support::fresh_dir;

pub(crate) const TOKEN: &str = "recorded-token";
pub(crate) const GH_VERSION: &str = "2.104.0";

pub(crate) struct Reply {
    pub(crate) body: Vec<u8>,
    pub(crate) link_next: bool,
}

pub(crate) type Routes = BTreeMap<String, Reply>;

pub(crate) struct Server {
    pub(crate) api: String,
    requests: Arc<Mutex<Vec<String>>>,
}

impl Server {
    pub(crate) fn api_on_another_loopback_address(&self) -> String {
        self.api.replace("127.0.0.1", "127.0.0.2")
    }

    pub(crate) fn requests(&self) -> Vec<String> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    pub(crate) fn contents_requests(&self) -> Vec<String> {
        self.requests()
            .into_iter()
            .filter(|target| target.contains("/contents/"))
            .collect()
    }
}

fn answer(stream: &TcpStream, routes: &Routes, log: &Mutex<Vec<String>>) {
    let mut reader = BufReader::new(stream);
    let mut request_line = String::new();
    if reader.read_line(&mut request_line).is_err() {
        return;
    }
    let target = request_line
        .split_whitespace()
        .nth(1)
        .unwrap_or_default()
        .to_owned();
    let mut authorized = false;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        authorized |= header.to_ascii_lowercase().starts_with("authorization:")
            && header.trim_end().ends_with(&format!("Bearer {TOKEN}"));
    }
    log.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(target.clone());
    let (status, body, paging) = match routes.get(&target) {
        _ if !authorized => (
            "401 Unauthorized",
            b"{\"message\":\"Bad credentials\"}".to_vec(),
            "",
        ),
        Some(reply) => (
            "200 OK",
            reply.body.clone(),
            if reply.link_next {
                "link: <http://127.0.0.1/next>; rel=\"next\"\r\n"
            } else {
                ""
            },
        ),
        None => ("404 Not Found", b"{\"message\":\"Not Found\"}".to_vec(), ""),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: application/octet-stream\r\n{paging}content-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    let mut stream = stream;
    stream.write_all(head.as_bytes()).ok();
    stream.write_all(&body).ok();
}

pub(crate) fn start(routes: Routes) -> Server {
    let listener = TcpListener::bind("0.0.0.0:0").unwrap_or_else(|e| unreachable!("{e}"));
    let address = listener
        .local_addr()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let requests = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&requests);
    thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            answer(&stream, &routes, &log);
        }
    });
    Server {
        api: format!("http://127.0.0.1:{}", address.port()),
        requests,
    }
}

fn reply(body: impl Into<Vec<u8>>) -> Reply {
    Reply {
        body: body.into(),
        link_next: false,
    }
}

pub(crate) fn contents(text: &str) -> String {
    let encoded = STANDARD.encode(text);
    let wrapped: Vec<&str> = encoded
        .as_bytes()
        .chunks(60)
        .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
        .collect();
    json!({"type": "file", "encoding": "base64", "content": wrapped.join("\n") + "\n"}).to_string()
}

pub(crate) fn release_json(world: &World) -> Value {
    let template = fs::read_to_string(data("release.json"))
        .unwrap_or_else(|e| unreachable!("release.json: {e}"));
    let mut release: Value =
        serde_json::from_str(&template).unwrap_or_else(|e| unreachable!("release.json: {e}"));
    let asset_template = release["assets"][0].clone();
    release["name"] = json!(world.release.name);
    release["tag_name"] = json!(world.release.tag_name);
    release["draft"] = json!(world.release.draft);
    release["prerelease"] = json!(world.release.prerelease);
    release["assets"] = Value::Array(
        world
            .release
            .assets
            .iter()
            .map(|asset| {
                let mut value = asset_template.clone();
                value["id"] = json!(asset.id);
                value["name"] = json!(asset.name);
                value
            })
            .collect(),
    );
    release
}

pub(crate) fn add_world(routes: &mut Routes, world: &World) {
    let source = world.formula.source.to_string();
    let commit = world.commits.first().map_or(COMMIT, String::as_str);
    let release = release_json(world);
    routes.insert(
        format!("/repos/{source}"),
        reply(json!({"id": 1, "default_branch": "main"}).to_string()),
    );
    routes.insert(
        format!("/repos/{source}/releases?per_page=100&page=1"),
        reply(Value::Array(vec![release.clone()]).to_string()),
    );
    routes.insert(
        format!("/repos/{source}/releases/tags/{}", world.tag),
        reply(release.to_string()),
    );
    routes.insert(
        format!("/repos/{source}/git/ref/tags/{}", world.tag),
        reply(json!({"object": {"type": "commit", "sha": commit}}).to_string()),
    );
    for (id, bytes) in &world.bodies {
        routes.insert(
            format!("/repos/{source}/releases/assets/{id}"),
            reply(bytes.clone()),
        );
    }
    for (path, text) in &world.files {
        routes.insert(
            format!("/repos/{source}/contents/{path}?ref={commit}"),
            reply(contents(text)),
        );
    }
}

pub(crate) fn add_recorded_taskrock_files(routes: &mut Routes) {
    for (path, name) in [
        (
            "crates/taskrock/Cargo.toml",
            "contents-crate-Cargo.toml.json",
        ),
        ("Cargo.toml", "contents-workspace-Cargo.toml.json"),
    ] {
        routes.insert(
            format!("/repos/tailrocks/taskrock/contents/{path}?ref={COMMIT}"),
            reply(recorded_json(name)),
        );
    }
}

pub(crate) fn add_raw(routes: &mut Routes, target: &str, body: &str, link_next: bool) {
    routes.insert(
        target.to_owned(),
        Reply {
            body: body.as_bytes().to_vec(),
            link_next,
        },
    );
}

pub(crate) const DEFAULT_ATTESTED_REF: &str = "tailrocks/taskrock=refs/tags/v0.4.1 tailrocks/velnor-new=refs/tags/tools-v0.1.118 acme/alpha=refs/tags/v1.0.0 acme/beta=refs/tags/v1.0.0 acme/gamma=refs/tags/v1.0.0 acme/app=refs/tags/v1.0.0 acme/widget=refs/tags/v1.2.3";

fn sh_quote(text: &str) -> String {
    text.replace('\'', "'\\''")
}

pub(crate) fn write_mise_shim(
    dir: &Path,
    log: &Path,
    mode: &str,
    attested_ref: &str,
    digest: &str,
) {
    let script = format!(
        "#!/bin/sh\nSHIM_LOG='{}'\nSHIM_MODE='{}'\nSHIM_ATTESTED_REF='{}'\nSHIM_ATTESTED_DIGEST='{}'\n{{\n  printf 'call\\n'\n  for argument in \"$@\"; do printf 'arg:%s\\n' \"$argument\"; done\n  printf 'gh_token:%s\\n' \"${{GH_TOKEN-unset}}\"\n  printf 'github_token:%s\\n' \"${{GITHUB_TOKEN-unset}}\"\n}} >> \"$SHIM_LOG\"\nif [ \"$SHIM_MODE\" = leak ]; then\n  printf 'denied for token %s\\n' \"$GH_TOKEN\" >&2\n  exit 1\nfi\nprevious=''\nrepo=''\nfor argument in \"$@\"; do\n  case \"$previous\" in\n    --repo) repo=$argument ;;\n    --source-ref)\n      [ -n \"$SHIM_ATTESTED_REF\" ] || exit 1\n      matched=0\n      for item in $SHIM_ATTESTED_REF; do\n        if [ \"$argument\" = \"$item\" ] || [ \"$repo=$argument\" = \"$item\" ]; then matched=1; break; fi\n      done\n      [ \"$matched\" = 1 ] || exit 1\n      ;;\n    --source-digest | --signer-digest) [ \"$argument\" = \"$SHIM_ATTESTED_DIGEST\" ] || exit 1 ;;\n  esac\n  previous=$argument\ndone\nexit 0\n",
        sh_quote(&log.to_string_lossy()),
        sh_quote(mode),
        sh_quote(attested_ref),
        sh_quote(digest),
    );
    let shim = dir.join("mise");
    fs::write(&shim, script).unwrap_or_else(|e| unreachable!("{e}"));
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| unreachable!("{e}"));
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ShimCall {
    pub(crate) args: Vec<String>,
    pub(crate) gh_token: String,
    pub(crate) github_token: String,
}

pub(crate) struct Run {
    scratch: velnor_test_support::ScratchDir,
    pub(crate) checkout: PathBuf,
    pub(crate) candidate: PathBuf,
    pub(crate) output: PathBuf,
    shim_dir: PathBuf,
    shim_log: PathBuf,
}

impl Run {
    pub(crate) fn new(name: &str, config: &str) -> Self {
        let scratch = fresh_dir("velnor-ci-homebrew", name);
        let root = fs::canonicalize(&*scratch).unwrap_or_else(|e| unreachable!("{e}"));
        let checkout = root.join("checkout");
        let shim_dir = root.join("shim");
        for directory in [
            checkout.join(".velnor"),
            checkout.join("Formula"),
            shim_dir.clone(),
        ] {
            fs::create_dir_all(directory).unwrap_or_else(|e| unreachable!("{e}"));
        }
        fs::write(checkout.join(".velnor/homebrew.toml"), config)
            .unwrap_or_else(|e| unreachable!("{e}"));
        let shim_log = root.join("shim.log");
        write_mise_shim(&shim_dir, &shim_log, "", DEFAULT_ATTESTED_REF, COMMIT);
        Self {
            candidate: root.join("candidate"),
            output: root.join("github-output.txt"),
            shim_log,
            scratch,
            checkout,
            shim_dir,
        }
    }

    pub(crate) fn configure_shim(&self, mode: &str, attested_ref: &str, digest: &str) {
        write_mise_shim(&self.shim_dir, &self.shim_log, mode, attested_ref, digest);
    }

    pub(crate) fn root(&self) -> PathBuf {
        fs::canonicalize(&*self.scratch).unwrap_or_else(|e| unreachable!("{e}"))
    }

    pub(crate) fn existing(&self, name: &str, text: &str) -> PathBuf {
        let path = self.checkout.join("Formula").join(format!("{name}.rb"));
        fs::write(&path, text).unwrap_or_else(|e| unreachable!("{e}"));
        path
    }

    pub(crate) fn command(&self, server: &Server, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        command
            .current_dir(&self.checkout)
            .args(["homebrew", "update"])
            .args(args)
            .env_clear()
            .env("PATH", &self.shim_dir)
            .env("HOME", self.root())
            .env("TMPDIR", std::env::temp_dir())
            .env("GITHUB_TOKEN", TOKEN)
            .env("GITHUB_REPOSITORY", "tailrocks/homebrew-tap")
            .env("GITHUB_API_URL", &server.api)
            .env("GITHUB_OUTPUT", &self.output)
            .env("VELNOR_GH_VERSION", GH_VERSION);
        command
    }

    pub(crate) fn go(&self, server: &Server, args: &[&str]) -> Output {
        self.command(server, args)
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"))
    }

    pub(crate) fn go_to_candidate(&self, server: &Server, extra: &[&str]) -> Output {
        let candidate = self.candidate.to_string_lossy().into_owned();
        let mut args = vec!["--candidate-dir", candidate.as_str()];
        args.extend_from_slice(extra);
        self.go(server, &args)
    }

    pub(crate) fn outputs(&self) -> String {
        fs::read_to_string(&self.output).unwrap_or_default()
    }

    pub(crate) fn candidate_formula(&self, name: &str) -> Option<String> {
        fs::read_to_string(self.candidate.join("Formula").join(format!("{name}.rb"))).ok()
    }

    pub(crate) fn shim_calls(&self) -> Vec<ShimCall> {
        let log = fs::read_to_string(&self.shim_log).unwrap_or_default();
        let mut calls: Vec<ShimCall> = Vec::new();
        for line in log.lines() {
            if line == "call" {
                calls.push(ShimCall {
                    args: Vec::new(),
                    gh_token: String::new(),
                    github_token: String::new(),
                });
            } else if let Some(call) = calls.last_mut() {
                if let Some(argument) = line.strip_prefix("arg:") {
                    call.args.push(argument.to_owned());
                } else if let Some(value) = line.strip_prefix("gh_token:") {
                    value.clone_into(&mut call.gh_token);
                } else if let Some(value) = line.strip_prefix("github_token:") {
                    value.clone_into(&mut call.github_token);
                }
            }
        }
        calls
    }
}

pub(crate) fn exists(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok()
}

pub(crate) fn text(output: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    )
}
