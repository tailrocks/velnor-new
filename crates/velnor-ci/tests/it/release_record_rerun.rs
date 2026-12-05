// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::net::TcpListener;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;

use velnor_ci::github::tag_ref_path;

use crate::support::repo;

pub(crate) const MERGE: &str = "1111111111111111111111111111111111111111";
const PLZ: &str = "[workspace]\ngit_tag_name = \"{{ package }}-v{{ version }}\"\ngit_release_draft = true\nrelease_always = false\nsemver_check = false\npublish_no_verify = true\n";
pub(crate) const ONLY_TOOLS: &str =
    r#"{"releases":[{"package_name":"tools","prs":[],"tag":"tools-v0.1.0","version":"0.1.0"}]}"#;
pub(crate) const NOTHING: &str = r#"{"releases":[]}"#;

static CHECKOUTS: AtomicUsize = AtomicUsize::new(0);

pub(crate) struct Checkout(pub(crate) PathBuf);

impl Checkout {
    pub(crate) fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "velnor-ci-rerun-{}-{}",
            std::process::id(),
            CHECKOUTS.fetch_add(1, Ordering::Relaxed)
        ));
        fs::remove_dir_all(&dir).ok();
        fs::create_dir_all(&dir).unwrap_or_else(|e| unreachable!("{e}"));
        let checkout = Self(dir);
        for (folder, name) in [("", "app"), ("tools", "tools")] {
            checkout.write(
                &join(folder, "Cargo.toml"),
                &format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n"),
            );
            checkout.write(&join(folder, "src/lib.rs"), "");
            checkout.write(&join(folder, "release-plz.toml"), PLZ);
        }
        checkout
    }

    pub(crate) fn write(&self, path: &str, text: &str) -> PathBuf {
        let file = self.0.join(path);
        fs::create_dir_all(file.parent().unwrap_or(Path::new("")))
            .unwrap_or_else(|e| unreachable!("{e}"));
        fs::write(&file, text).unwrap_or_else(|e| unreachable!("{e}"));
        file
    }
}

impl Drop for Checkout {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn join(folder: &str, file: &str) -> String {
    if folder.is_empty() {
        file.to_owned()
    } else {
        format!("{folder}/{file}")
    }
}

const LISTING: &str = "/repos/tailrocks/velnor-new/releases?per_page=100&page=1";
const RECORDED: [&str; 2] = ["app=app-v0.1.0", "tools=tools-v0.1.0"];
const PUSH_ACCESS: &str = "recovery";

struct Api {
    url: String,
    seen: Arc<Mutex<Vec<(String, String)>>>,
}

impl Api {
    fn requests(&self) -> Vec<(String, String)> {
        self.seen
            .lock()
            .map_or_else(|_| Vec::new(), |seen| seen.clone())
    }

    fn authorizations(&self, listing: bool) -> Vec<String> {
        self.requests()
            .into_iter()
            .filter(|(path, _)| (path == LISTING) == listing)
            .map(|(_, authorization)| authorization)
            .collect()
    }
}

fn serve(responses: BTreeMap<String, String>, drafts_visible_to: &str) -> Api {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let url = format!(
        "http://{}",
        listener
            .local_addr()
            .unwrap_or_else(|e| unreachable!("{e}"))
    );
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&seen);
    let visible = format!("Bearer {drafts_visible_to}");
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut line = String::new();
            let mut reader = BufReader::new(&stream);
            reader.read_line(&mut line).ok();
            let mut authorization = String::new();
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).ok();
                if header.trim_end().is_empty() {
                    break;
                }
                if let Some((name, value)) = header.split_once(':')
                    && name.eq_ignore_ascii_case("authorization")
                {
                    value.trim().clone_into(&mut authorization);
                }
            }
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            let (status, body) = if path == LISTING && authorization != visible {
                ("200 OK", "[]")
            } else {
                responses
                    .get(&path)
                    .map_or(("404 Not Found", "{}"), |body| ("200 OK", body.as_str()))
            };
            if let Ok(mut log) = log.lock() {
                log.push((path, authorization));
            }
            let reply = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).ok();
        }
    });
    Api { url, seen }
}

pub(crate) fn commit(sha: &str) -> String {
    format!(r#"{{"object":{{"type":"commit","sha":"{sha}"}}}}"#)
}

fn draft(author: &str, kind: &str) -> String {
    format!(
        r#"[{{"id":7,"tag_name":"app-v0.1.0","draft":true,"author":{{"login":"{author}","type":"{kind}"}},"upload_url":"x"}}]"#
    )
}

fn api(author: &str, kind: &str, drafts_visible_to: &str) -> Api {
    let repo = repo();
    let mut responses = BTreeMap::new();
    for tag in ["app-v0.1.0", "tools-v0.1.0"] {
        responses.insert(tag_ref_path(&repo, tag), commit(MERGE));
    }
    responses.insert(LISTING.to_owned(), draft(author, kind));
    serve(responses, drafts_visible_to)
}

pub(crate) fn record_command(checkout: &Checkout, app: &str) -> Command {
    let first = checkout.write("release-0.json", NOTHING);
    let second = checkout.write("release-1.json", ONLY_TOOLS);
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .args(["release", "record", "--repo", "tailrocks/velnor-new"])
        .args(["--verified-commit", MERGE, "--app", app])
        .args([
            "--config",
            "release-plz.toml",
            "--config",
            "tools/release-plz.toml",
        ])
        .arg(first)
        .arg(second)
        .current_dir(&checkout.0);
    command
}

fn rerun(
    checkout: &Checkout,
    api: &Api,
    output: &Path,
    app: &str,
    recovery: Option<&str>,
) -> Output {
    let toolchain = std::env::var("RUSTUP_TOOLCHAIN").unwrap_or_else(|_| "stable".to_owned());
    let mut command = record_command(checkout, app);
    command
        .env("GITHUB_TOKEN", "recorded")
        .env("GITHUB_API_URL", &api.url)
        .env("GITHUB_OUTPUT", output)
        .env("RUSTUP_TOOLCHAIN", toolchain)
        .env_remove("VELNOR_RELEASE_RECOVERY_TOKEN");
    if let Some(token) = recovery {
        command.env("VELNOR_RELEASE_RECOVERY_TOKEN", token);
    }
    command.output().unwrap_or_else(|e| unreachable!("{e}"))
}

fn recorded_tags(output: &Path) -> Vec<String> {
    fs::read_to_string(output)
        .unwrap_or_default()
        .lines()
        .filter(|line| !line.contains("_commit="))
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_default_app_rerun_skips_the_draft_its_token_cannot_see_and_records_the_others() {
    let checkout = Checkout::new();
    let output = checkout.0.join("github-output");
    let api = api("velnor-release[bot]", "Bot", PUSH_ACCESS);
    let result = rerun(&checkout, &api, &output, "velnor-release", None);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(
        fs::read_to_string(&output).unwrap_or_default(),
        format!("tools=tools-v0.1.0\ntools_commit={MERGE}\n")
    );
    assert_ne!(api.authorizations(true), Vec::<String>::new());
    for authorization in api
        .authorizations(true)
        .iter()
        .chain(&api.authorizations(false))
    {
        assert_eq!(authorization, "Bearer recorded");
    }
}

#[test]
fn recovers_a_custom_app_draft_when_release_plz_reports_no_releases() {
    let checkout = Checkout::new();
    let output = checkout.0.join("github-output");
    let api = api("jackin-release[bot]", "Bot", PUSH_ACCESS);
    let result = rerun(
        &checkout,
        &api,
        &output,
        "jackin-release",
        Some(PUSH_ACCESS),
    );
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(recorded_tags(&output), RECORDED);
    assert_ne!(api.authorizations(true), Vec::<String>::new());
    for authorization in api.authorizations(true) {
        assert_eq!(authorization, "Bearer recovery");
    }
    assert_ne!(api.authorizations(false), Vec::<String>::new());
    for authorization in api.authorizations(false) {
        assert_eq!(authorization, "Bearer recorded");
    }
}

#[test]
fn a_custom_app_without_the_recovery_token_lists_no_drafts_and_records_nothing() {
    let checkout = Checkout::new();
    let output = checkout.0.join("github-output");
    let api = api("jackin-release[bot]", "Bot", PUSH_ACCESS);
    let result = rerun(&checkout, &api, &output, "jackin-release", None);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(api.requests(), Vec::new());
    assert_eq!(fs::read_to_string(&output).unwrap_or_default(), "");
}

#[test]
fn a_recovery_token_that_cannot_see_the_drafts_fails_instead_of_recording_the_rest() {
    let checkout = Checkout::new();
    let output = checkout.0.join("github-output");
    let api = api("jackin-release[bot]", "Bot", PUSH_ACCESS);
    let result = rerun(
        &checkout,
        &api,
        &output,
        "jackin-release",
        Some("without-push"),
    );
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert_eq!(api.authorizations(true), ["Bearer without-push"]);
    assert_eq!(fs::read_to_string(&output).unwrap_or_default(), "");
}

#[test]
fn a_rerun_records_nothing_when_the_draft_belongs_to_someone_else() {
    let checkout = Checkout::new();
    let output = checkout.0.join("github-output");
    let api = api("tailrocks-reviewer", "User", PUSH_ACCESS);
    let result = rerun(
        &checkout,
        &api,
        &output,
        "jackin-release",
        Some(PUSH_ACCESS),
    );
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    assert!(
        String::from_utf8_lossy(&result.stderr)
            .contains("was created by tailrocks-reviewer (User), not by jackin-release[bot]")
    );
    assert_eq!(fs::read_to_string(&output).unwrap_or_default(), "");
}

#[test]
fn a_shared_bot_is_refused_as_the_app_before_any_request() {
    for slug in ["github-actions", "dependabot"] {
        let checkout = Checkout::new();
        let api = api("velnor-release[bot]", "Bot", PUSH_ACCESS);
        let output = checkout.0.join("github-output");
        let result = rerun(&checkout, &api, &output, slug, Some(PUSH_ACCESS));
        assert_eq!(result.status.code(), Some(2), "{slug}: {result:?}");
        assert!(String::from_utf8_lossy(&result.stderr).contains("shared bot"));
        assert_eq!(api.requests(), Vec::new());
    }
}

#[test]
fn cargo_metadata_runs_with_only_the_allowlisted_environment() {
    let checkout = Checkout::new();
    let shim = checkout.write(
        "shim/cargo",
        "#!/bin/sh\n/usr/bin/env > \"${0%/*}/seen\"\nexit 1\n",
    );
    fs::set_permissions(&shim, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let output = checkout.0.join("github-output");
    let path = format!("{}:/usr/bin:/bin", checkout.0.join("shim").display());
    let result = record_command(&checkout, "velnor-release")
        .env_clear()
        .env("PATH", path)
        .env("HOME", &checkout.0)
        .env("RUSTUP_TOOLCHAIN", "stable")
        .env("GITHUB_TOKEN", "recorded")
        .env("VELNOR_RELEASE_RECOVERY_TOKEN", "recovery")
        .env("GITHUB_API_URL", "http://127.0.0.1:9")
        .env("GITHUB_OUTPUT", &output)
        .env("RUSTC_WRAPPER", "wrapper")
        .env("CANARY_SECRET", "canary")
        .env("MISE_DATA_DIR", &checkout.0)
        .env("MISE_GLOBAL_CONFIG_FILE", "global")
        .env("MISE_TRUSTED_CONFIG_PATHS", "trusted")
        .env("MISE_CONFIG_DIR", "config")
        .env("MISE_CACHE_DIR", "cache")
        .env("RUSTUP_DIST_SERVER", "server")
        .env("__MISE_ACTIVE_WRAPPERS", "wrappers")
        .env("MISE_CANARY_SECRET", "canary")
        .env("MISE_GITHUB_TOKEN", "canary")
        .env("RUSTUP_CANARY_SECRET", "canary")
        .env("MBX_CANARY_SECRET", "canary")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let seen = fs::read_to_string(checkout.0.join("shim/seen")).unwrap_or_default();
    let names: Vec<&str> = seen
        .lines()
        .filter_map(|line| line.split_once('=').map(|(name, _)| name))
        .collect();
    for kept in [
        "PATH",
        "HOME",
        "RUSTUP_TOOLCHAIN",
        "MISE_DATA_DIR",
        "MISE_GLOBAL_CONFIG_FILE",
        "MISE_TRUSTED_CONFIG_PATHS",
        "MISE_CONFIG_DIR",
        "MISE_CACHE_DIR",
        "RUSTUP_DIST_SERVER",
        "__MISE_ACTIVE_WRAPPERS",
    ] {
        assert!(names.contains(&kept), "{kept} missing from {names:?}");
    }
    for dropped in [
        "GITHUB_TOKEN",
        "VELNOR_RELEASE_RECOVERY_TOKEN",
        "RUSTC_WRAPPER",
        "CANARY_SECRET",
        "MISE_CANARY_SECRET",
        "MISE_GITHUB_TOKEN",
        "RUSTUP_CANARY_SECRET",
        "MBX_CANARY_SECRET",
    ] {
        assert!(!names.contains(&dropped), "{dropped} reached cargo");
    }
}
