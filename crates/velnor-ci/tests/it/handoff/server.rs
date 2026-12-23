// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod jobs;

use std::collections::BTreeMap;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::ops::RangeInclusive;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;
use std::time::Duration;

use jobs::{FakeJob, attempt_route};

pub(crate) const REPOSITORY: &str = "acme/app";
pub(crate) const RUN: u64 = 7;

#[derive(Debug, Clone)]
struct Stored {
    id: u64,
    zip: Vec<u8>,
    visible_after: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UploadFault {
    TakesNothing,
    NeverAnswers,
    TakesSlowly,
}

const SLOW_PARTS: usize = 8;
const SLOW_GAP: Duration = Duration::from_millis(700);

#[derive(Debug, Default)]
struct State {
    artifacts: BTreeMap<String, Stored>,
    uploading: BTreeMap<String, Vec<u8>>,
    jobs: Vec<FakeJob>,
    job_calls: usize,
    jobs_fail: Option<RangeInclusive<usize>>,
    attempt: u32,
    attempt_started: String,
    counts: BTreeMap<&'static str, usize>,
    remaining: Option<u64>,
    listings: usize,
    next_id: u64,
    download_pace: (Duration, bool),
    faulty_uploads: Option<(UploadFault, usize)>,
}

#[derive(Debug, Clone)]
pub(crate) struct Server {
    pub(crate) url: String,
    state: Arc<Mutex<State>>,
}

fn lock(state: &Mutex<State>) -> std::sync::MutexGuard<'_, State> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Server {
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap_or_else(|e| unreachable!("{e}"));
        let url = format!(
            "http://{}",
            listener
                .local_addr()
                .unwrap_or_else(|e| unreachable!("{e}"))
        );
        let state = Arc::new(Mutex::new(State {
            remaining: Some(5000),
            next_id: 100,
            attempt: 1,
            ..State::default()
        }));
        let (base, shared) = (url.clone(), Arc::clone(&state));
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (base, shared) = (base.clone(), Arc::clone(&shared));
                thread::spawn(move || answer(stream, &base, &shared));
            }
        });
        Self { url, state }
    }

    pub(crate) fn put_artifact(&self, name: &str, zip: Vec<u8>) {
        let mut state = lock(&self.state);
        let id = state.next_id;
        state.next_id += 1;
        state.artifacts.insert(
            name.to_owned(),
            Stored {
                id,
                zip,
                visible_after: 0,
            },
        );
    }

    pub(crate) fn pace_downloads(&self, gap: Duration, stall: bool) {
        lock(&self.state).download_pace = (gap, stall);
    }

    pub(crate) fn fault_uploads(&self, fault: UploadFault, times: usize) {
        lock(&self.state).faulty_uploads = Some((fault, times));
    }

    pub(crate) fn artifact(&self, name: &str) -> Option<Vec<u8>> {
        lock(&self.state)
            .artifacts
            .get(name)
            .map(|stored| stored.zip.clone())
    }

    pub(crate) fn has_artifact(&self, name: &str) -> bool {
        lock(&self.state).artifacts.contains_key(name)
    }

    pub(crate) fn count(&self, kind: &str) -> usize {
        lock(&self.state).counts.get(kind).copied().unwrap_or(0)
    }

    pub(crate) fn put_artifact_from_listing(&self, name: &str, zip: Vec<u8>, listing: usize) {
        self.put_artifact(name, zip);
        if let Some(stored) = lock(&self.state).artifacts.get_mut(name) {
            stored.visible_after = listing;
        }
    }

    pub(crate) fn set_remaining(&self, remaining: Option<u64>) {
        lock(&self.state).remaining = remaining;
    }
}

fn read_request(stream: &mut TcpStream, state: &Mutex<State>) -> Option<(String, String, Vec<u8>)> {
    let mut head = Vec::new();
    let mut byte = [0_u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if stream.read(&mut byte).ok()? == 0 {
            return None;
        }
        head.push(byte[0]);
    }
    let text = String::from_utf8_lossy(&head).into_owned();
    let mut first = text.lines().next()?.split_whitespace();
    let (method, path) = (first.next()?.to_owned(), first.next()?.to_owned());
    let fault = (method == "PUT").then(|| next_upload(state)).flatten();
    if fault == Some(UploadFault::TakesNothing) {
        thread::sleep(Duration::from_mins(5));
        return None;
    }
    let length = text
        .lines()
        .find_map(|line| {
            line.to_ascii_lowercase()
                .strip_prefix("content-length:")
                .map(str::to_owned)
        })
        .and_then(|value| value.trim().parse::<usize>().ok())
        .unwrap_or(0);
    let mut body = vec![0_u8; length];
    if fault == Some(UploadFault::TakesSlowly) {
        for part in body.chunks_mut(length.div_ceil(SLOW_PARTS).max(1)) {
            thread::sleep(SLOW_GAP);
            stream.read_exact(part).ok()?;
        }
    } else {
        stream.read_exact(&mut body).ok()?;
    }
    if fault == Some(UploadFault::NeverAnswers) {
        thread::sleep(Duration::from_mins(5));
        return None;
    }
    Some((method, path, body))
}

fn next_upload(state: &Mutex<State>) -> Option<UploadFault> {
    count(state, "upload");
    let mut state = lock(state);
    let (fault, left) = state.faulty_uploads?;
    state.faulty_uploads = left.checked_sub(1).map(|left| (fault, left));
    (left > 0).then_some(fault)
}

const TRICKLE: usize = 24;

fn reply(stream: &mut TcpStream, status: u16, body: &[u8], (gap, stall): (Duration, bool)) {
    let head = format!(
        "HTTP/1.1 {status} Reply\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len()
    );
    drop(stream.write_all(head.as_bytes()));
    drop(stream.flush());
    let paced = !gap.is_zero() || stall;
    let (first, rest) = body.split_at(if paced { body.len().min(TRICKLE) } else { 0 });
    for byte in first.chunks(1) {
        drop(stream.write_all(byte));
        drop(stream.flush());
        thread::sleep(gap);
    }
    if stall {
        thread::sleep(Duration::from_mins(5));
    }
    drop(stream.write_all(rest));
}

fn answer(mut stream: TcpStream, base: &str, state: &Mutex<State>) {
    let Some((method, path, body)) = read_request(&mut stream, state) else {
        return;
    };
    let (route, query) = path.split_once('?').unwrap_or((path.as_str(), ""));
    let runs = format!("/repos/{REPOSITORY}/actions/runs/{RUN}");
    let (status, payload) = match (method.as_str(), route) {
        ("GET", "/rate_limit") => lock(state).remaining.map_or_else(
            || (500, br#"{"message":"rate limit is unavailable"}"#.to_vec()),
            |remaining| {
                let body =
                    serde_json::json!({ "resources": { "core": { "remaining": remaining } } });
                (200, body.to_string().into_bytes())
            },
        ),
        ("GET", route) if route == format!("{runs}/artifacts") => {
            count(state, "list");
            list(state, query)
        }
        ("GET", route) if route.starts_with(&format!("{runs}/attempts/")) => {
            attempt_route(state, &route[runs.len() + "/attempts/".len()..])
        }
        ("GET", route) if route.starts_with(&format!("/repos/{REPOSITORY}/actions/artifacts/")) => {
            count(state, "download");
            download(state, route)
        }
        ("POST", route) if route.ends_with("/CreateArtifact") => create(base, &body),
        ("PUT", route) if route.starts_with("/blob/") => {
            lock(state)
                .uploading
                .insert(route["/blob/".len()..].to_owned(), body);
            (201, Vec::new())
        }
        ("POST", route) if route.ends_with("/FinalizeArtifact") => finalize(state, &body),
        _ => (404, br#"{"message":"not found"}"#.to_vec()),
    };
    let pace = if route.starts_with(&format!("/repos/{REPOSITORY}/actions/artifacts/")) {
        lock(state).download_pace
    } else {
        (Duration::ZERO, false)
    };
    reply(&mut stream, status, &payload, pace);
}

fn count(state: &Mutex<State>, kind: &'static str) {
    *lock(state).counts.entry(kind).or_insert(0) += 1;
}

fn list(state: &Mutex<State>, query: &str) -> (u16, Vec<u8>) {
    let mut state = lock(state);
    let filter = query
        .split('&')
        .find_map(|pair| pair.strip_prefix("name="))
        .map(str::to_owned);
    state.listings += 1;
    let listings = state.listings;
    let visible: Vec<String> = state
        .artifacts
        .iter()
        .filter(|(name, stored)| {
            filter.as_ref().is_none_or(|wanted| wanted == *name) && stored.visible_after <= listings
        })
        .map(|(name, stored)| format!(r#"{{"id":{},"name":"{name}","expired":false}}"#, stored.id))
        .collect();
    let page = if query.contains("page=1") || !query.contains("page=") {
        visible
    } else {
        Vec::new()
    };
    (
        200,
        format!(
            r#"{{"total_count":{},"artifacts":[{}]}}"#,
            page.len(),
            page.join(",")
        )
        .into_bytes(),
    )
}

fn download(state: &Mutex<State>, route: &str) -> (u16, Vec<u8>) {
    let id: Option<u64> = route
        .rsplit('/')
        .nth(1)
        .and_then(|segment| segment.parse().ok());
    let state = lock(state);
    state
        .artifacts
        .values()
        .find(|stored| Some(stored.id) == id)
        .map_or((404, Vec::new()), |stored| (200, stored.zip.clone()))
}

fn json(body: &[u8]) -> serde_json::Value {
    serde_json::from_slice(body).unwrap_or_default()
}

fn create(base: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let name = json(body)["name"].as_str().unwrap_or_default().to_owned();
    (
        200,
        serde_json::json!({ "ok": true, "signed_upload_url": format!("{base}/blob/{name}") })
            .to_string()
            .into_bytes(),
    )
}

fn finalize(state: &Mutex<State>, body: &[u8]) -> (u16, Vec<u8>) {
    let name = json(body)["name"].as_str().unwrap_or_default().to_owned();
    let mut state = lock(state);
    let Some(zip) = state.uploading.remove(&name) else {
        return (404, Vec::new());
    };
    let id = state.next_id;
    state.next_id += 1;
    state.artifacts.insert(
        name,
        Stored {
            id,
            zip,
            visible_after: 0,
        },
    );
    (
        200,
        serde_json::json!({ "ok": true, "artifact_id": id.to_string() })
            .to_string()
            .into_bytes(),
    )
}
