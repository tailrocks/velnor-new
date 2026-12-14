// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use velnor_ci::error::CiError;
use velnor_ci::github::GitHub;

use super::fake::paginate;

#[derive(Debug, Clone)]
pub(super) struct FakeTapPull {
    pub(super) number: u64,
    pub(super) head_sha: String,
}

#[derive(Debug, Clone)]
pub(super) struct FakeTapBlob {
    pub(super) encoding: String,
    pub(super) size: u64,
    pub(super) content: String,
    pub(super) status: Option<u16>,
}

impl FakeTapBlob {
    pub(super) fn from_text(text: &str, wrap_cols: usize) -> Self {
        let encoded = STANDARD.encode(text);
        let content = if wrap_cols == 0 {
            encoded
        } else {
            encoded
                .as_bytes()
                .chunks(wrap_cols)
                .map(|chunk| std::str::from_utf8(chunk).unwrap_or_default())
                .collect::<Vec<_>>()
                .join("\n")
                + "\n"
        };
        Self {
            encoding: "base64".to_owned(),
            size: text.len() as u64,
            content,
            status: None,
        }
    }
}

#[derive(Debug, Clone)]
pub(super) struct FakeTapTree {
    pub(super) truncated: bool,
    pub(super) status: Option<u16>,
    pub(super) entries: Vec<(String, String, String, String)>,
}

pub(super) struct FakeTapState {
    pub(super) tap: String,
    pub(super) default_branch: String,
    pub(super) branch_tip: String,
    pub(super) repo_status: Option<u16>,
    pub(super) pulls: Vec<FakeTapPull>,
    pub(super) shift_after_first_page2: Option<Vec<FakeTapPull>>,
    pub(super) always_shift_pulls: bool,
    pub(super) trees: BTreeMap<String, FakeTapTree>,
    pub(super) blobs: BTreeMap<String, FakeTapBlob>,
    pub(super) requests: Vec<String>,
    pub(super) listing_epoch: usize,
}

impl FakeTapState {
    pub(super) fn new(tap: &str, branch: &str, tip: &str) -> Self {
        Self {
            tap: tap.to_owned(),
            default_branch: branch.to_owned(),
            branch_tip: tip.to_owned(),
            repo_status: None,
            pulls: Vec::new(),
            shift_after_first_page2: None,
            always_shift_pulls: false,
            trees: BTreeMap::new(),
            blobs: BTreeMap::new(),
            requests: Vec::new(),
            listing_epoch: 0,
        }
    }
}

pub(super) struct FakeTapGitHub(pub(super) Mutex<FakeTapState>);

impl FakeTapGitHub {
    pub(super) fn new(state: FakeTapState) -> Self {
        Self(Mutex::new(state))
    }

    pub(super) fn state(&self) -> MutexGuard<'_, FakeTapState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl GitHub for FakeTapGitHub {
    fn get(&self, path: &str) -> Result<String, CiError> {
        let mut st = self.state();
        st.requests.push(path.to_owned());
        let prefix = format!("/repos/{}", st.tap);
        let rest = path
            .strip_prefix(&prefix)
            .ok_or_else(|| CiError::missing(format!("GET {path}: http status: 404")))?;
        if rest.is_empty() {
            if let Some(code) = st.repo_status {
                return Err(CiError::missing(format!("GET {path}: http status: {code}")));
            }
            return Ok(json!({ "id": 2, "default_branch": st.default_branch }).to_string());
        }
        if let Some(query) = rest.strip_prefix("/pulls?state=open&sort=created&direction=asc&") {
            return tap_get_pulls(&mut st, query);
        }
        if let Some(branch) = rest.strip_prefix("/branches/") {
            let decoded = branch
                .replace("%2F", "/")
                .replace("%23", "#")
                .replace("%26", "&");
            return Ok(json!({ "name": decoded, "commit": { "sha": st.branch_tip } }).to_string());
        }
        if let Some(sha) = rest
            .strip_prefix("/git/trees/")
            .and_then(|tail| tail.strip_suffix("?recursive=1"))
        {
            return tap_get_tree(&st, path, sha);
        }
        if let Some(sha) = rest.strip_prefix("/git/blobs/") {
            return tap_get_blob(&st, path, sha);
        }
        Err(CiError::missing(format!("GET {path}: http status: 404")))
    }
}

fn tap_get_pulls(st: &mut FakeTapState, query: &str) -> Result<String, CiError> {
    let page: usize = query
        .strip_prefix("per_page=100&page=")
        .and_then(|value| value.parse().ok())
        .ok_or_else(|| CiError::new(format!("unexpected query {query}")))?;
    if page == 1 {
        st.listing_epoch += 1;
        if st.always_shift_pulls {
            let epoch = st.listing_epoch;
            if let Some(first) = st.pulls.first_mut() {
                first.head_sha = format!("{epoch:040x}");
            }
        }
    }
    let body = paginate(&st.pulls, query, |pull| {
        json!({
            "number": pull.number,
            "head": { "sha": pull.head_sha, "repo": Value::Null }
        })
    })?;
    if page == 2
        && let Some(shifted) = st.shift_after_first_page2.take()
    {
        st.pulls = shifted;
    }
    Ok(body)
}

fn tap_get_tree(st: &FakeTapState, path: &str, sha: &str) -> Result<String, CiError> {
    let tree = st
        .trees
        .get(sha)
        .ok_or_else(|| CiError::missing(format!("GET {path}: http status: 404")))?;
    if let Some(code) = tree.status {
        return Err(CiError::new(format!("GET {path}: http status: {code}")));
    }
    let entries: Vec<Value> = tree
        .entries
        .iter()
        .map(|(p, mode, kind, blob_sha)| {
            json!({
                "path": p,
                "mode": mode,
                "type": kind,
                "sha": blob_sha,
            })
        })
        .collect();
    Ok(json!({ "truncated": tree.truncated, "tree": entries }).to_string())
}

fn tap_get_blob(st: &FakeTapState, path: &str, sha: &str) -> Result<String, CiError> {
    let blob = st
        .blobs
        .get(sha)
        .ok_or_else(|| CiError::missing(format!("GET {path}: http status: 404")))?;
    if let Some(code) = blob.status {
        return Err(CiError::new(format!("GET {path}: http status: {code}")));
    }
    Ok(json!({
        "encoding": blob.encoding,
        "size": blob.size,
        "content": blob.content,
    })
    .to_string())
}
