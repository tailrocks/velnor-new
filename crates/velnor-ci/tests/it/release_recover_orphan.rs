// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::process::Output;
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};
use velnor_ci::github::tag_ref_path;

use crate::release_record_rerun::{Checkout, MERGE, commit, record_command};
use crate::support::repo;

const RELEASES: &str = "/repos/tailrocks/velnor-new/releases";
const LISTING: &str = "/repos/tailrocks/velnor-new/releases?per_page=100&page=1";
const TOKEN: &str = "orphan-recovery-token";
const NOTES: &str = "### Fixed\n\n- the orphan";

struct Api {
    url: String,
    posts: Arc<Mutex<Vec<(String, String, Value)>>>,
}

fn serve(app_commit: &str) -> Api {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
    let url = format!(
        "http://{}",
        listener
            .local_addr()
            .unwrap_or_else(|e| unreachable!("{e}"))
    );
    let repo = repo();
    let refs: BTreeMap<String, String> = ["app-v0.1.0", "tools-v0.1.0"]
        .iter()
        .map(|tag| {
            let sha = if tag.starts_with("app") {
                app_commit
            } else {
                MERGE
            };
            (tag_ref_path(&repo, tag), commit(sha))
        })
        .collect();
    let posts = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&posts);
    let created = Arc::new(Mutex::new(None::<String>));
    thread::spawn(move || {
        for mut stream in listener.incoming().flatten() {
            let mut reader = BufReader::new(&stream);
            let mut line = String::new();
            reader.read_line(&mut line).ok();
            let (mut authorization, mut length) = (String::new(), 0_usize);
            loop {
                let mut header = String::new();
                reader.read_line(&mut header).ok();
                if header.trim_end().is_empty() {
                    break;
                }
                if let Some((name, value)) = header.split_once(':') {
                    if name.eq_ignore_ascii_case("authorization") {
                        value.trim().clone_into(&mut authorization);
                    } else if name.eq_ignore_ascii_case("content-length") {
                        length = value.trim().parse().unwrap_or(0);
                    }
                }
            }
            let mut sent = vec![0; length];
            reader.read_exact(&mut sent).ok();
            let mut words = line.split_whitespace();
            let (method, path) = (
                words.next().unwrap_or_default(),
                words.next().unwrap_or_default().to_owned(),
            );
            let mut stored = created
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let (status, body) = if method == "POST" && path == RELEASES {
                let request: Value = serde_json::from_slice(&sent).unwrap_or(Value::Null);
                let answer = json!({
                    "id": 9,
                    "tag_name": request["tag_name"],
                    "draft": request["draft"],
                    "author": {"login": "jackin-release[bot]", "type": "Bot"},
                    "upload_url": "x",
                })
                .to_string();
                *stored = Some(answer.clone());
                if let Ok(mut log) = log.lock() {
                    log.push((path, authorization, request));
                }
                ("201 Created", answer)
            } else if path == LISTING {
                (
                    "200 OK",
                    format!("[{}]", stored.clone().unwrap_or_default()),
                )
            } else {
                refs.get(&path)
                    .map_or(("404 Not Found", "{}".to_owned()), |body| {
                        ("200 OK", body.clone())
                    })
            };
            let reply = format!(
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(reply.as_bytes()).ok();
        }
    });
    Api { url, posts }
}

fn checkout(changelog: &str) -> Checkout {
    let checkout = Checkout::new();
    checkout.write("CHANGELOG.md", changelog);
    checkout
}

fn record(checkout: &Checkout, api: &Api, output: &Path) -> Output {
    let toolchain = std::env::var("RUSTUP_TOOLCHAIN").unwrap_or_else(|_| "stable".to_owned());
    record_command(checkout, "jackin-release")
        .env("GITHUB_TOKEN", "recorded")
        .env("VELNOR_RELEASE_RECOVERY_TOKEN", TOKEN)
        .env("GITHUB_API_URL", &api.url)
        .env("GITHUB_OUTPUT", output)
        .env("RUSTUP_TOOLCHAIN", toolchain)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
}

fn changelog(version: &str) -> String {
    format!(
        "# Changelog\n\n## [Unreleased]\n\n## [{version}](https://example.test) - 2026-12-06\n\n{NOTES}\n\n## [0.0.1] - 2026-01-01\n\n- older\n"
    )
}

#[test]
fn an_orphan_tag_under_a_custom_app_gets_a_draft_that_the_record_step_outputs() {
    let checkout = checkout(&changelog("0.1.0"));
    let output = checkout.0.join("github-output");
    let api = serve(MERGE);
    let result = record(&checkout, &api, &output);
    assert_eq!(result.status.code(), Some(0), "{result:?}");
    assert_eq!(
        fs::read_to_string(&output).unwrap_or_default(),
        format!("app=app-v0.1.0\ntools=tools-v0.1.0\napp_commit={MERGE}\ntools_commit={MERGE}\n")
    );
    let posts = api.posts.lock().map_or_else(|_| Vec::new(), |p| p.clone());
    assert_eq!(
        posts,
        [(
            RELEASES.to_owned(),
            format!("Bearer {TOKEN}"),
            json!({
                "tag_name": "app-v0.1.0",
                "target_commitish": MERGE,
                "name": "app-v0.1.0",
                "body": NOTES,
                "draft": true,
                "prerelease": false,
            })
        )]
    );
    let shown = format!(
        "{}{}{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr),
        fs::read_to_string(&output).unwrap_or_default()
    );
    assert!(!shown.contains(TOKEN), "{shown}");
}

#[test]
fn a_rerun_records_the_draft_it_created_instead_of_creating_another() {
    let checkout = checkout(&changelog("0.1.0"));
    let output = checkout.0.join("github-output");
    let api = serve(MERGE);
    assert_eq!(record(&checkout, &api, &output).status.code(), Some(0));
    fs::remove_file(&output).ok();
    let again = record(&checkout, &api, &output);
    assert_eq!(again.status.code(), Some(0), "{again:?}");
    assert!(
        fs::read_to_string(&output)
            .unwrap_or_default()
            .starts_with("app=app-v0.1.0\n")
    );
    assert_eq!(api.posts.lock().map_or(0, |posts| posts.len()), 1);
}

#[test]
fn an_orphan_tag_on_another_commit_creates_no_draft_and_records_nothing() {
    let elsewhere = "3333333333333333333333333333333333333333";
    let checkout = checkout(&changelog("0.1.0"));
    let output = checkout.0.join("github-output");
    let api = serve(elsewhere);
    let result = record(&checkout, &api, &output);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let said = String::from_utf8_lossy(&result.stderr);
    assert!(
        said.contains(&format!(
            "tag app-v0.1.0 is on {elsewhere}, not on the verified commit {MERGE}"
        )),
        "{said}"
    );
    assert_eq!(api.posts.lock().map_or(1, |posts| posts.len()), 0);
    assert_eq!(fs::read_to_string(&output).unwrap_or_default(), "");
}

#[test]
fn an_orphan_tag_without_a_changelog_section_halts_and_names_the_manual_remedy() {
    let checkout = checkout(&changelog("0.2.0"));
    let output = checkout.0.join("github-output");
    let api = serve(MERGE);
    let result = record(&checkout, &api, &output);
    assert_eq!(result.status.code(), Some(1), "{result:?}");
    let said = String::from_utf8_lossy(&result.stderr);
    assert!(
        said.contains("CHANGELOG.md has no section for 0.1.0"),
        "{said}"
    );
    assert!(
        said.contains("gh release create app-v0.1.0 --draft"),
        "{said}"
    );
    assert_eq!(api.posts.lock().map_or(1, |posts| posts.len()), 0);
    assert_eq!(fs::read_to_string(&output).unwrap_or_default(), "");
}
