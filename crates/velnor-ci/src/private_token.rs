// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::HashSet;

use serde::Deserialize;

use crate::cache::encode;
use crate::error::CiError;
use crate::github::{GitHub, GitHubGraphql};

const QUEUE_PREFIX: &str = "gh-readonly-queue/";
const REFS_HEADS: &str = "refs/heads/";
const SHA_LENGTH: usize = 40;
const REFS_PAGE: usize = 100;
const COMPARE_PAGE: usize = 100;
const COMPARE_PAGES: usize = 3;
const QUEUE_ENTRIES: usize = 100;
const QUEUE_QUERY: &str = "query($owner:String!,$name:String!,$branch:String!){repository(owner:$owner,name:$name){mergeQueue(branch:$branch){entries(first:100){totalCount nodes{pullRequest{number} headCommit{oid} baseCommit{oid}}}}}}";

#[derive(Debug, PartialEq, Eq)]
pub struct QueueEntry {
    pub base: String,
    pub number: u64,
    pub base_commit: String,
}

#[derive(Deserialize)]
struct Pull {
    user: Author,
    head: Head,
}

#[derive(Deserialize)]
struct Author {
    login: String,
}

#[derive(Deserialize)]
struct Head {
    repo: Option<HeadRepo>,
}

#[derive(Deserialize)]
struct HeadRepo {
    full_name: String,
}

#[derive(Deserialize)]
struct QueueRef {
    r#ref: String,
    object: RefObject,
}

#[derive(Deserialize)]
struct RefObject {
    sha: String,
}

#[derive(Deserialize)]
struct GraphqlAnswer {
    data: GraphqlData,
}

#[derive(Deserialize)]
struct GraphqlData {
    repository: GraphqlRepository,
}

#[derive(Deserialize)]
struct GraphqlRepository {
    #[serde(rename = "mergeQueue")]
    merge_queue: MergeQueue,
}

#[derive(Deserialize)]
struct MergeQueue {
    entries: GraphqlEntries,
}

#[derive(Deserialize)]
struct GraphqlEntries {
    #[serde(rename = "totalCount")]
    total_count: usize,
    nodes: Vec<GraphqlEntry>,
}

#[derive(Debug, Deserialize)]
pub struct GraphqlEntry {
    #[serde(rename = "pullRequest")]
    pull_request: GraphqlPullRequest,
    #[serde(rename = "headCommit")]
    head_commit: Option<GraphqlCommit>,
    #[serde(rename = "baseCommit")]
    base_commit: Option<GraphqlCommit>,
}

#[derive(Debug, Deserialize)]
struct GraphqlPullRequest {
    number: u64,
}

#[derive(Debug, Deserialize)]
struct GraphqlCommit {
    oid: String,
}

#[derive(Deserialize)]
struct Comparison {
    total_commits: usize,
    commits: Vec<CompareCommit>,
}

#[derive(Deserialize)]
struct CompareCommit {
    sha: String,
}

pub fn parse_queue_ref(head_ref: &str) -> Result<QueueEntry, CiError> {
    let malformed = || {
        CiError::new(format!(
            "merge_group.head_ref `{head_ref}` is not gh-readonly-queue/<base>/pr-<number>-<sha>"
        ))
    };
    let name = head_ref.strip_prefix(REFS_HEADS).unwrap_or(head_ref);
    let (path, last) = name.rsplit_once('/').ok_or_else(malformed)?;
    let base = path.strip_prefix(QUEUE_PREFIX).ok_or_else(malformed)?;
    let (number, sha) = last
        .strip_prefix("pr-")
        .and_then(|rest| rest.split_once('-'))
        .ok_or_else(malformed)?;
    let digits = !number.is_empty() && number.bytes().all(|byte| byte.is_ascii_digit());
    if base.is_empty() || !digits || !is_sha(sha) {
        return Err(malformed());
    }
    Ok(QueueEntry {
        base: base.to_owned(),
        number: number.parse().map_err(|_| malformed())?,
        base_commit: sha.to_ascii_lowercase(),
    })
}

fn is_sha(text: &str) -> bool {
    text.len() == SHA_LENGTH && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

pub fn check(
    head_ref: &str,
    repository: &str,
    event_sha: &str,
    github: &dyn GitHubGraphql,
) -> Result<(), CiError> {
    let entry = parse_queue_ref(head_ref)?;
    authenticate(&entry, repository, github)?;
    let nodes = merge_queue_entries(&entry, repository, github)?;
    bind_entry(&entry, event_sha, &nodes)?;
    for (earlier, commit) in entries_in_checkout(&entry, repository, event_sha, github)? {
        authenticate(&earlier, repository, github)?;
        bind_entry(&earlier, &commit, &nodes)?;
    }
    Ok(())
}

fn merge_queue_entries(
    entry: &QueueEntry,
    repository: &str,
    github: &dyn GitHubGraphql,
) -> Result<Vec<GraphqlEntry>, CiError> {
    let (owner, name) = repository.split_once('/').ok_or_else(|| {
        CiError::new(format!(
            "GITHUB_REPOSITORY `{repository}` is not owner/name"
        ))
    })?;
    let variables = serde_json::json!({ "owner": owner, "name": name, "branch": entry.base });
    let text = github.graphql(QUEUE_QUERY, &variables.to_string())?;
    let answer: GraphqlAnswer = serde_json::from_str(&text)
        .map_err(|e| CiError::new(format!("the merge queue answer is not readable: {e}")))?;
    let entries = answer.data.repository.merge_queue.entries;
    if entries.total_count > QUEUE_ENTRIES {
        return Err(CiError::new(format!(
            "the merge queue for {} has {} entries, more than the {QUEUE_ENTRIES} that can be authenticated",
            entry.base, entries.total_count
        )));
    }
    Ok(entries.nodes)
}

pub fn bind_entry(
    entry: &QueueEntry,
    head_commit: &str,
    nodes: &[GraphqlEntry],
) -> Result<(), CiError> {
    let node = nodes
        .iter()
        .find(|node| node.pull_request.number == entry.number)
        .ok_or_else(|| {
            CiError::new(format!(
                "the merge queue does not list pull request #{}",
                entry.number
            ))
        })?;
    let (Some(node_base), Some(node_head)) = (&node.base_commit, &node.head_commit) else {
        return Err(CiError::new(format!(
            "the merge queue entry of pull request #{} has no commits",
            entry.number
        )));
    };
    if !node_base.oid.eq_ignore_ascii_case(&entry.base_commit) {
        return Err(CiError::new(format!(
            "the merge queue entry of pull request #{} has base commit {}, but its queue ref names {}",
            entry.number, node_base.oid, entry.base_commit
        )));
    }
    if !node_head.oid.eq_ignore_ascii_case(head_commit) {
        return Err(CiError::new(format!(
            "the merge queue entry of pull request #{} has head commit {}, but its queue ref is at {head_commit}",
            entry.number, node_head.oid
        )));
    }
    Ok(())
}

fn authenticate(entry: &QueueEntry, repository: &str, github: &dyn GitHub) -> Result<(), CiError> {
    let path = format!("/repos/{repository}/pulls/{}", entry.number);
    let text = github.get(&path)?;
    let pull: Pull = serde_json::from_str(&text)
        .map_err(|e| CiError::new(format!("GET {path} is not readable: {e}")))?;
    let full_name = pull.head.repo.as_ref().map(|repo| repo.full_name.as_str());
    if full_name != Some(repository) {
        return Err(CiError::new(format!(
            "pull request #{} comes from {}, not from {repository}",
            entry.number,
            full_name.unwrap_or("a deleted repository")
        )));
    }
    if pull.user.login.to_ascii_lowercase().ends_with("[bot]") {
        return Err(CiError::new(format!(
            "pull request #{} is by {}, a bot, and a bot's pull request gets no private-source token",
            entry.number, pull.user.login
        )));
    }
    Ok(())
}

fn entries_in_checkout(
    entry: &QueueEntry,
    repository: &str,
    event_sha: &str,
    github: &dyn GitHub,
) -> Result<Vec<(QueueEntry, String)>, CiError> {
    let base: Vec<String> = entry.base.split('/').map(encode).collect();
    let path = format!(
        "/repos/{repository}/git/matching-refs/heads/{QUEUE_PREFIX}{}/?per_page={REFS_PAGE}",
        base.join("/")
    );
    let text = github.get(&path)?;
    let refs: Vec<QueueRef> = serde_json::from_str(&text)
        .map_err(|e| CiError::new(format!("GET {path} is not readable: {e}")))?;
    if refs.len() >= REFS_PAGE {
        return Err(CiError::new(format!(
            "the merge queue for {} has {} or more entries, too many to authenticate",
            entry.base, REFS_PAGE
        )));
    }
    let mut ours = None;
    let mut others = Vec::new();
    for queued in refs {
        let parsed = parse_queue_ref(&queued.r#ref)?;
        if parsed.base != entry.base {
            continue;
        }
        if !is_sha(&queued.object.sha) {
            return Err(CiError::new(format!(
                "queue ref {} points at `{}`, not a commit",
                queued.r#ref, queued.object.sha
            )));
        }
        if parsed.number == entry.number && parsed.base_commit == entry.base_commit {
            ours = Some(queued.object.sha);
        } else {
            others.push((parsed, queued.object.sha));
        }
    }
    let checkout = ours.ok_or_else(|| {
        CiError::new(format!(
            "the merge queue does not list pr-{}-{}",
            entry.number, entry.base_commit
        ))
    })?;
    if !checkout.eq_ignore_ascii_case(event_sha) {
        return Err(CiError::new(format!(
            "the queue ref of pr-{} is at {checkout} now, but this run's event checked out {event_sha}; the queue was rebuilt",
            entry.number
        )));
    }
    if others.is_empty() {
        return Ok(Vec::new());
    }
    let in_checkout = commits_since_base(&entry.base, &checkout, repository, github)?;
    Ok(others
        .into_iter()
        .filter(|(_, group)| in_checkout.contains(&group.to_ascii_lowercase()))
        .collect())
}

fn commits_since_base(
    base: &str,
    checkout: &str,
    repository: &str,
    github: &dyn GitHub,
) -> Result<HashSet<String>, CiError> {
    let base: Vec<String> = base.split('/').map(encode).collect();
    let base = base.join("/");
    let mut shas = HashSet::new();
    for page in 1..=COMPARE_PAGES {
        let path = format!(
            "/repos/{repository}/compare/{base}...{checkout}?per_page={COMPARE_PAGE}&page={page}"
        );
        let text = github.get(&path)?;
        let comparison: Comparison = serde_json::from_str(&text)
            .map_err(|e| CiError::new(format!("GET {path} is not readable: {e}")))?;
        shas.extend(
            comparison
                .commits
                .into_iter()
                .map(|c| c.sha.to_ascii_lowercase()),
        );
        if shas.len() >= comparison.total_commits {
            return Ok(shas);
        }
    }
    Err(CiError::new(format!(
        "the queue checkout {checkout} holds more than {} commits beyond {base}, too many to authenticate",
        COMPARE_PAGES * COMPARE_PAGE
    )))
}
