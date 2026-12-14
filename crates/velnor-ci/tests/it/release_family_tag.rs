// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use crate::support::fresh_dir;

const VERIFIED: &str = "1111111111111111111111111111111111111111";

fn start_fake_server() -> (String, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let addr = listener
        .local_addr()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let count = Arc::new(AtomicUsize::new(0));
    let served = Arc::clone(&count);
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            served.fetch_add(1, Ordering::SeqCst);
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            if reader.read_line(&mut line).is_err() {
                continue;
            }
            let path = line
                .split_whitespace()
                .nth(1)
                .unwrap_or_default()
                .to_owned();
            let mut headers = BTreeMap::new();
            loop {
                let mut header = String::new();
                if reader.read_line(&mut header).is_err() {
                    break;
                }
                let Some((key, value)) = header.trim_end().split_once(':') else {
                    break;
                };
                headers.insert(key.to_ascii_lowercase(), value.trim().to_owned());
            }
            let length = headers
                .get("content-length")
                .and_then(|v| v.parse().ok())
                .unwrap_or(0);
            let mut body = vec![0_u8; length];
            let _ = reader.read_exact(&mut body);
            let payload = if path.contains("/git/ref/tags/") {
                format!(r#"{{"object":{{"type":"commit","sha":"{VERIFIED}"}}}}"#)
            } else if path.contains("/releases") || path.contains("matching-refs") {
                "[]".to_owned()
            } else {
                "{}".to_owned()
            };
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{payload}",
                payload.len()
            );
            let _ = stream.write_all(reply.as_bytes());
        }
    });
    (format!("http://{addr}"), count)
}

fn write_metadata(dir: &Path, version: &str) -> PathBuf {
    let path = dir.join("metadata.json");
    let json = format!(r#"{{"packages":[{{"name":"widget","version":"{version}"}}]}}"#);
    fs::write(&path, json).unwrap_or_else(|e| unreachable!("{e}"));
    path
}

fn run_family_tag(
    dir: &Path,
    api: &str,
    tag_pattern: &str,
    version: &str,
    require_stable: bool,
    assets_env: Option<&str>,
) -> Output {
    let metadata = write_metadata(dir, version);
    let output_file = dir.join("github-output");
    fs::write(&output_file, "").unwrap_or_else(|e| unreachable!("{e}"));
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    cmd.env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
        .env("HOME", dir)
        .env("TMPDIR", dir)
        .env("GITHUB_API_URL", api)
        .env("GITHUB_TOKEN", "test-token")
        .env("GITHUB_OUTPUT", &output_file);
    if let Some(assets) = assets_env {
        cmd.env("VELNOR_TAP_LINUX_X64_ASSETS", assets);
    }
    cmd.args([
        "release",
        "family-tag",
        "--repo",
        "acme/widget",
        "--verified-commit",
        VERIFIED,
        "--tag-pattern",
        tag_pattern,
        "--package",
        "widget",
    ]);
    if require_stable {
        cmd.arg("--require-stable-version");
    }
    cmd.arg(&metadata);
    cmd.output().unwrap_or_else(|e| unreachable!("{e}"))
}

#[test]
fn require_stable_version_rejects_prerelease_and_build_metadata_with_zero_requests() {
    let dir = fresh_dir("velnor-ci-family-tag", "versions");
    let (api, requests) = start_fake_server();
    let valid_assets = r#"[["widget","widget-linux-x64.tar.gz"]]"#;

    let ok = run_family_tag(
        dir.path(),
        &api,
        "v{{ version }}",
        "1.2.3",
        true,
        Some(valid_assets),
    );
    assert!(
        ok.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&ok.stderr)
    );
    let stdout = String::from_utf8_lossy(&ok.stdout);
    assert!(stdout.contains("tag=v1.2.3"), "{stdout}");
    assert!(requests.load(Ordering::SeqCst) > 0);

    for bad in ["1.2.3-rc.1", "1.2.3+build"] {
        let before = requests.load(Ordering::SeqCst);
        let out = run_family_tag(
            dir.path(),
            &api,
            "v{{ version }}",
            bad,
            true,
            Some(valid_assets),
        );
        assert!(!out.status.success());
        assert_eq!(requests.load(Ordering::SeqCst), before);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains(&format!(
                "a Homebrew tap requires a family version of MAJOR.MINOR.PATCH, found {bad:?}"
            )),
            "{stderr}"
        );
    }

    let before = requests.load(Ordering::SeqCst);
    let legacy_ok = run_family_tag(dir.path(), &api, "v{{ version }}", "1.2.3", false, None);
    assert!(legacy_ok.status.success());
    assert!(requests.load(Ordering::SeqCst) > before);

    let before_legacy_err = requests.load(Ordering::SeqCst);
    let legacy_err = run_family_tag(
        dir.path(),
        &api,
        "v{{ version }}",
        "1.2.3-rc.1",
        false,
        None,
    );
    assert!(!legacy_err.status.success());
    assert_eq!(requests.load(Ordering::SeqCst), before_legacy_err);
    let legacy_stderr = String::from_utf8_lossy(&legacy_err.stderr);
    assert!(
        legacy_stderr.contains("family package version must be a stable X.Y.Z version"),
        "{legacy_stderr}"
    );
}

#[test]
fn require_stable_version_checks_expanded_date_assets_and_env_before_api_requests() {
    let dir = fresh_dir("velnor-ci-family-tag", "assets");
    let (api, requests) = start_fake_server();
    let date_assets = r#"[["widget","widget-2026-11-{{ version }}-linux-x64.tar.gz"]]"#;

    for pattern in ["{{ version }}", "v{{ version }}"] {
        let before = requests.load(Ordering::SeqCst);
        let out = run_family_tag(dir.path(), &api, pattern, "28.1.0", true, Some(date_assets));
        assert!(!out.status.success());
        assert_eq!(requests.load(Ordering::SeqCst), before);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            stderr.contains("formula \"widget\" has a linux-x64 archive name \"widget-2026-11-28.1.0-linux-x64.tar.gz\" that is not valid for its Homebrew tag form"),
            "{stderr}"
        );
    }

    let prefixed = run_family_tag(
        dir.path(),
        &api,
        "tools-v{{ version }}",
        "28.1.0",
        true,
        Some(date_assets),
    );
    assert!(
        prefixed.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&prefixed.stderr)
    );
    let stdout = String::from_utf8_lossy(&prefixed.stdout);
    assert!(stdout.contains("tag=tools-v28.1.0"), "{stdout}");

    for bad_env in [None, Some("{bad json"), Some("[]")] {
        let before = requests.load(Ordering::SeqCst);
        let out = run_family_tag(dir.path(), &api, "v{{ version }}", "1.2.3", true, bad_env);
        assert!(!out.status.success());
        assert_eq!(requests.load(Ordering::SeqCst), before);
    }

    let before = requests.load(Ordering::SeqCst);
    let bad_tag = run_family_tag(
        dir.path(),
        &api,
        "widget-v{{ version }}-final",
        "1.2.3",
        true,
        Some(r#"[["widget","widget-linux-x64.tar.gz"]]"#),
    );
    assert!(!bad_tag.status.success());
    assert_eq!(requests.load(Ordering::SeqCst), before);
}
