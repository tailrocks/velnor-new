// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpListener;
use std::process::{Command, Output};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use serde_json::{Value, json};

use crate::io::Repo;

type ResultTest = Result<(), Box<dyn std::error::Error>>;

const TOKEN: &str = "fixture-token";
const HEAD: &str = "1111111111111111111111111111111111111111";
const MERGE: &str = "2222222222222222222222222222222222222222";
const SUMMARY_LIMIT: usize = 60_000;

struct Posted {
    method: String,
    path: String,
    authorization: String,
    body: String,
}

struct Api {
    url: String,
    connections: Arc<Mutex<usize>>,
    posts: Arc<Mutex<Vec<Posted>>>,
}

impl Api {
    fn start(host: &str, post_status: u16) -> Result<Self, Box<dyn std::error::Error>> {
        let listener = TcpListener::bind(format!("{host}:0"))?;
        let url = format!("http://{host}:{}", listener.local_addr()?.port());
        let connections = Arc::new(Mutex::new(0));
        let posts = Arc::new(Mutex::new(Vec::new()));
        let (count, seen) = (Arc::clone(&connections), Arc::clone(&posts));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                *count.lock().unwrap_or_else(PoisonError::into_inner) += 1;
                serve(stream, post_status, &seen).ok();
            }
        });
        Ok(Self {
            url,
            connections,
            posts,
        })
    }

    fn connections(&self) -> usize {
        *self
            .connections
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn posts(&self) -> Vec<Posted> {
        self.posts
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .drain(..)
            .collect()
    }
}

fn serve(
    stream: std::net::TcpStream,
    post_status: u16,
    seen: &Mutex<Vec<Posted>>,
) -> std::io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut first = String::new();
    reader.read_line(&mut first)?;
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let path = parts.next().unwrap_or_default().to_owned();
    let (mut authorization, mut length) = (String::new(), 0_usize);
    loop {
        let mut line = String::new();
        if reader.read_line(&mut line)? == 0 || line.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            match name.to_ascii_lowercase().as_str() {
                "authorization" => value.trim().clone_into(&mut authorization),
                "content-length" => length = value.trim().parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    let mut body = vec![0_u8; length];
    reader.read_exact(&mut body)?;
    let status = if method == "POST" {
        seen.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(Posted {
                method,
                path,
                authorization,
                body: String::from_utf8_lossy(&body).into_owned(),
            });
        post_status
    } else {
        404
    };
    let answer = if status == 201 { "{\"id\":1}" } else { "{}" };
    let mut stream = stream;
    write!(
        stream,
        "HTTP/1.1 {status} X\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{answer}",
        answer.len()
    )
}

fn waste_lane() -> Value {
    let mut lane = crate::report::lane();
    lane["invocations"][0]["compilations"][0]["restored"] = json!(true);
    lane
}

fn stage(repo: &Repo, lane: &Value) -> ResultTest {
    let folder = repo.root().join("artifacts/ci-metrics-rust");
    fs::create_dir_all(&folder)?;
    fs::write(folder.join("ci-metrics.json"), lane.to_string())?;
    Ok(())
}

fn check_command(
    repo: &Repo,
    api: &str,
    token: &str,
    needs: &str,
    producers: Option<&str>,
) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .args(["report", "--check"])
        .arg(repo.root().join("artifacts"))
        .args(["--check-run", "Cache"])
        .env("GITHUB_API_URL", api)
        .env("GITHUB_TOKEN", token)
        .env("GITHUB_REPOSITORY", "owner/repo")
        .env("GITHUB_RUN_ID", "1")
        .env("GITHUB_RUN_ATTEMPT", "1")
        .env("GITHUB_SHA", MERGE)
        .env("VELNOR_REPORT_HEAD_SHA", HEAD)
        .env("VELNOR_REPORT_NEEDS", needs)
        .env_remove("VELNOR_REPORT_PRODUCERS")
        .env_remove("VELNOR_REPORT_JOB_STATUS")
        .env_remove("GITHUB_STEP_SUMMARY");
    if let Some(producers) = producers {
        command.env("VELNOR_REPORT_PRODUCERS", producers);
    }
    command
}

fn check_run(repo: &Repo, api: &str, token: &str, needs: &str, producers: Option<&str>) -> Output {
    check_command(repo, api, token, needs, producers)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
}

const RUST_OK: &str = r#"{"rust":{"result":"success"}}"#;

fn only_post(api: &Api) -> Result<(Posted, Value), Box<dyn std::error::Error>> {
    let mut posts = api.posts();
    assert_eq!(posts.len(), 1, "one check run is posted");
    let post = posts.remove(0);
    let body: Value = serde_json::from_str(&post.body)?;
    Ok((post, body))
}

#[test]
fn waste_is_published_as_a_failed_check_run_on_the_head_commit_and_the_step_passes() -> ResultTest {
    let repo = Repo::new("check-run-waste");
    stage(&repo, &waste_lane())?;
    let api = Api::start("127.0.0.1", 201)?;
    let output = check_run(&repo, &api.url, TOKEN, RUST_OK, None);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let (post, body) = only_post(&api)?;
    assert_eq!(
        (post.method.as_str(), post.path.as_str()),
        ("POST", "/repos/owner/repo/check-runs")
    );
    assert_eq!(post.authorization, format!("Bearer {TOKEN}"));
    assert_eq!(body["name"], "Cache");
    assert_eq!(body["head_sha"], HEAD);
    assert_eq!(body["status"], "completed");
    assert_eq!(body["conclusion"], "failure");
    let summary = body["output"]["summary"].as_str().ok_or("summary")?;
    assert!(
        summary.contains("serde v1.0.0 compiled despite usable restored inputs"),
        "{summary}"
    );
    Ok(())
}

#[test]
fn a_clean_run_is_published_as_a_successful_check_run() -> ResultTest {
    let repo = Repo::new("check-run-clean");
    stage(&repo, &crate::report::lane())?;
    let api = Api::start("127.0.0.1", 201)?;
    let output = check_run(&repo, &api.url, TOKEN, RUST_OK, None);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let (_, body) = only_post(&api)?;
    assert_eq!(body["conclusion"], "success");
    assert_eq!(body["output"]["title"], "Cache: no waste");
    Ok(())
}

#[test]
fn without_a_token_nothing_is_published_and_the_step_passes_with_a_warning() -> ResultTest {
    let repo = Repo::new("check-run-no-token");
    stage(&repo, &waste_lane())?;
    let api = Api::start("127.0.0.1", 201)?;
    let output = check_run(&repo, &api.url, "", RUST_OK, None);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert!(api.posts().is_empty());
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout
            .lines()
            .any(|line| line.starts_with("::warning::The Cache check was not published")),
        "{stdout}"
    );
    Ok(())
}

#[test]
fn a_refused_publication_fails_the_step() -> ResultTest {
    let repo = Repo::new("check-run-refused");
    stage(&repo, &crate::report::lane())?;
    let api = Api::start("127.0.0.1", 403)?;
    let output = check_run(&repo, &api.url, TOKEN, RUST_OK, None);
    assert_eq!(api.posts().len(), 1);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("POST /repos/owner/repo/check-runs"),
        "{stderr}"
    );
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        stdout
            .lines()
            .any(|line| line.starts_with("::warning::The Cache check was not published")),
        "{stdout}"
    );
    Ok(())
}

#[test]
fn only_the_producer_lanes_need_metrics() -> ResultTest {
    let repo = Repo::new("check-run-producers");
    stage(&repo, &crate::report::lane())?;
    let needs = r#"{"rust-plan":{"result":"success"},"rust":{"result":"success"}}"#;
    let api = Api::start("127.0.0.1", 201)?;
    let output = check_run(&repo, &api.url, TOKEN, needs, Some("rust"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let (_, body) = only_post(&api)?;
    assert_eq!(body["conclusion"], "success");
    let missing = r#"{"rust-plan":{"result":"success"},"rust-test":{"result":"success"}}"#;
    let output = check_run(&repo, &api.url, TOKEN, missing, Some("rust-test"));
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let (_, body) = only_post(&api)?;
    assert_eq!(body["conclusion"], "failure");
    assert_eq!(body["output"]["title"], "Cache: problems found");
    let summary = body["output"]["summary"].as_str().ok_or("summary")?;
    assert!(
        summary.contains("missing metrics for lane rust-test"),
        "{summary}"
    );
    assert!(!summary.contains("rust-plan"), "{summary}");
    Ok(())
}

#[test]
fn a_token_is_never_sent_to_an_untrusted_api_url() -> ResultTest {
    let repo = Repo::new("check-run-untrusted");
    stage(&repo, &crate::report::lane())?;
    let api = Api::start("[::1]", 201)?;
    let output = check_run(&repo, &api.url, TOKEN, RUST_OK, None);
    assert_eq!(api.connections(), 0, "the token reached {}", api.url);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("refusing to send a token"), "{stderr}");
    Ok(())
}

#[test]
fn the_published_summary_is_cut_free_of_workflow_commands_and_fenced_past_any_backtick_run()
-> ResultTest {
    let repo = Repo::new("check-run-sanitised");
    let mut lane = waste_lane();
    lane["invocations"][0]["compilations"][0]["package"] = json!(format!(
        "evil\n::error::injected\n`````{}",
        "x".repeat(SUMMARY_LIMIT + 5_000)
    ));
    stage(&repo, &lane)?;
    let api = Api::start("127.0.0.1", 201)?;
    let output = check_run(&repo, &api.url, TOKEN, RUST_OK, None);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let (_, body) = only_post(&api)?;
    let summary = body["output"]["summary"].as_str().ok_or("summary")?;
    let lines: Vec<&str> = summary.lines().collect();
    let (fence, inner) = (lines[0], &lines[1..lines.len() - 1]);
    assert_eq!(lines[lines.len() - 1], fence.trim_end_matches("text"));
    assert!(
        fence.trim_end_matches("text").len() > 5,
        "fence {fence} is not longer than the backtick run"
    );
    assert!(
        inner.iter().all(|line| !line.starts_with("::")),
        "a workflow command line survived"
    );
    assert!(inner.iter().any(|line| line.starts_with("`````")));
    assert_eq!(inner.join("\n").chars().count(), SUMMARY_LIMIT);
    Ok(())
}

#[test]
fn a_failed_maintenance_job_turns_the_published_check_red() -> ResultTest {
    let repo = Repo::new("check-run-maintenance");
    stage(&repo, &crate::report::lane())?;
    let api = Api::start("127.0.0.1", 201)?;
    for (status, conclusion) in [("success", "success"), ("failure", "failure")] {
        let mut command = check_command(&repo, &api.url, TOKEN, RUST_OK, Some("rust"));
        command.env("VELNOR_REPORT_JOB_STATUS", status);
        let output = command.output()?;
        assert_eq!(output.status.code(), Some(0), "{output:?}");
        let (_, body) = only_post(&api)?;
        assert_eq!(body["conclusion"], conclusion, "{status}");
        let summary = body["output"]["summary"].as_str().ok_or("summary")?;
        assert_eq!(
            summary.contains("the cache maintenance job ended with status failure"),
            status == "failure",
            "{summary}"
        );
    }
    Ok(())
}

#[test]
fn waste_text_never_reaches_the_log_as_a_workflow_command() -> ResultTest {
    let repo = Repo::new("check-run-log");
    let mut lane = waste_lane();
    lane["invocations"][0]["compilations"][0]["package"] = json!("evil\n::error::injected");
    stage(&repo, &lane)?;
    let api = Api::start("127.0.0.1", 201)?;
    let output = check_run(&repo, &api.url, TOKEN, RUST_OK, None);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    assert_eq!(api.posts().len(), 1);
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(stdout.contains("injected"), "{stdout}");
    assert!(
        stdout
            .lines()
            .all(|line| !(line.starts_with("::") && line.contains("injected"))),
        "{stdout}"
    );
    Ok(())
}
