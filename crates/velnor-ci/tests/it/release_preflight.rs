// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_ci::github::{commit_pulls_path, compare_path, pull_commits_path, repo_path};
use velnor_ci::release_preflight::check_release_source;

use crate::support::{FakeGitHub, repo};

pub(crate) const VERIFIED: &str = "1111111111111111111111111111111111111111";
pub(crate) const PR_HEAD: &str = "2222222222222222222222222222222222222222";
const THIRTIETH: &str = "3333333333333333333333333333333333333333";
const UNPAGED: &str = "/repos/tailrocks/velnor-new/pulls/7/commits";
const APP: &str = "velnor-release";
pub(crate) const BOT_PATH: &str = "/users/velnor-release%5Bbot%5D";
const REFUSAL: &str = "release PRs must be squash-merged (or merged through a merge queue with squash) so the tag names the verified commit";

fn identity(fake: &mut FakeGitHub) {
    fake.respond(repo_path(&repo()), r#"{"id":7,"default_branch":"main"}"#);
    fake.respond(
        BOT_PATH.to_owned(),
        r#"{"id":42,"login":"velnor-release[bot]","type":"Bot"}"#,
    );
}

pub(crate) fn pull(number: u64, branch: &str, sha: &str) -> Value {
    json!({
        "number": number,
        "merged_at": "2026-12-01T00:00:00Z",
        "merge_commit_sha": VERIFIED,
        "user": {"id": 42, "login": "velnor-release[bot]", "type": "Bot"},
        "head": {
            "ref": branch,
            "sha": sha,
            "repo": {"id": 7, "full_name": "tailrocks/velnor-new"}
        },
        "base": {
            "ref": "main",
            "repo": {"id": 7, "full_name": "tailrocks/velnor-new"}
        }
    })
}

pub(crate) fn respond_pulls(fake: &mut FakeGitHub, items: &[Value]) {
    identity(fake);
    fake.respond(
        commit_pulls_path(&repo(), VERIFIED),
        &Value::Array(items.to_vec()).to_string(),
    );
}

fn pulls(fake: &mut FakeGitHub, items: &[(u64, &str, &str)]) {
    let list: Vec<Value> = items
        .iter()
        .map(|(number, branch, sha)| pull(*number, branch, sha))
        .collect();
    respond_pulls(fake, &list);
}

pub(crate) fn check_pull(pull: Value) -> Result<(), String> {
    let mut fake = FakeGitHub::default();
    respond_pulls(&mut fake, &[pull]);
    check(&fake)
}

fn compare(fake: &mut FakeGitHub, sha: &str, status: &str) {
    fake.respond(
        compare_path(&repo(), sha, VERIFIED),
        &format!(r#"{{"status":"{status}"}}"#),
    );
}

fn page_ending_with(last: &str) -> Vec<String> {
    let mut shas: Vec<String> = (1..30).map(|n| format!("{n:040x}")).collect();
    shas.push(last.to_owned());
    shas
}

fn commits(fake: &mut FakeGitHub, number: u64, shas: &[String]) {
    let body = shas
        .iter()
        .map(|sha| format!(r#"{{"sha":"{sha}"}}"#))
        .collect::<Vec<_>>()
        .join(",");
    fake.respond(pull_commits_path(&repo(), number), &format!("[{body}]"));
}

pub(crate) fn check(fake: &FakeGitHub) -> Result<(), String> {
    check_release_source(fake, &repo(), VERIFIED, &["release-plz-".to_owned()], APP)
        .map_err(|e| e.to_string())
}

#[test]
fn a_merge_commit_release_pr_is_refused() {
    let mut fake = FakeGitHub::default();
    pulls(&mut fake, &[(7, "release-plz-2026", PR_HEAD)]);
    commits(&mut fake, 7, &[PR_HEAD.to_owned()]);
    compare(&mut fake, PR_HEAD, "ahead");
    let error = check(&fake).err().unwrap_or_default();
    assert!(
        error.contains("#7") && error.contains(PR_HEAD) && error.contains(REFUSAL),
        "{error}"
    );
}

#[test]
fn a_release_pr_whose_unpaged_commits_end_on_an_ancestor_is_refused() {
    let mut fake = FakeGitHub::default();
    assert_eq!(pull_commits_path(&repo(), 7), UNPAGED);
    pulls(&mut fake, &[(7, "release-plz-2026", VERIFIED)]);
    commits(&mut fake, 7, &page_ending_with(THIRTIETH));
    compare(&mut fake, THIRTIETH, "ahead");
    let error = check(&fake).err().unwrap_or_default();
    assert!(
        error.contains("#7") && error.contains(THIRTIETH) && error.contains(REFUSAL),
        "{error}"
    );
}

#[test]
fn an_empty_release_pr_commit_list_is_refused() {
    let mut fake = FakeGitHub::default();
    pulls(&mut fake, &[(7, "release-plz-2026", PR_HEAD)]);
    commits(&mut fake, 7, &[]);
    let error = check(&fake).err().unwrap_or_default();
    assert!(
        error.contains("#7") && error.contains("no commits"),
        "{error}"
    );
}

#[test]
fn an_unknown_comparison_status_is_refused() {
    let mut fake = FakeGitHub::default();
    pulls(&mut fake, &[(7, "release-plz-2026", PR_HEAD)]);
    commits(&mut fake, 7, &[PR_HEAD.to_owned()]);
    compare(&mut fake, PR_HEAD, "unexpected");
    let error = check(&fake).err().unwrap_or_default();
    assert!(
        error.contains("#7") && error.contains("unknown comparison status unexpected"),
        "{error}"
    );
}

#[test]
fn a_squash_merged_release_pr_is_accepted() {
    let mut fake = FakeGitHub::default();
    pulls(&mut fake, &[(7, "release-plz-2026", PR_HEAD)]);
    commits(&mut fake, 7, &[PR_HEAD.to_owned()]);
    compare(&mut fake, PR_HEAD, "diverged");
    assert_eq!(check(&fake), Ok(()));
}

#[test]
fn a_release_pr_with_a_behind_comparison_is_accepted() {
    let mut fake = FakeGitHub::default();
    pulls(&mut fake, &[(7, "release-plz-2026", PR_HEAD)]);
    commits(&mut fake, 7, &[PR_HEAD.to_owned()]);
    compare(&mut fake, PR_HEAD, "behind");
    assert_eq!(check(&fake), Ok(()));
}

#[test]
fn a_release_pr_with_an_identical_comparison_is_accepted() {
    let mut fake = FakeGitHub::default();
    pulls(&mut fake, &[(7, "release-plz-2026", PR_HEAD)]);
    commits(&mut fake, 7, &[PR_HEAD.to_owned()]);
    compare(&mut fake, PR_HEAD, "identical");
    assert_eq!(check(&fake), Ok(()));
}

#[test]
fn a_release_pr_whose_last_commit_is_the_verified_commit_is_accepted() {
    let mut fake = FakeGitHub::default();
    pulls(&mut fake, &[(7, "release-plz-2026", VERIFIED)]);
    let first = 1;
    let earlier = format!("{first:040x}");
    let shas = page_ending_with(VERIFIED);
    assert_eq!(shas.first().map(String::as_str), Some(earlier.as_str()));
    compare(&mut fake, &earlier, "ahead");
    commits(&mut fake, 7, &shas);
    assert_eq!(check(&fake), Ok(()));
}

#[test]
fn a_pull_request_that_is_not_a_release_pr_is_not_asked_about() {
    let mut fake = FakeGitHub::default();
    pulls(&mut fake, &[(8, "feature/x", PR_HEAD)]);
    assert_eq!(check(&fake), Ok(()));
    pulls(&mut fake, &[]);
    assert_eq!(check(&fake), Ok(()));
    assert!(
        fake.requests()
            .iter()
            .all(|path| path != &repo_path(&repo()) && path != BOT_PATH),
        "{:?}",
        fake.requests()
    );
}

#[test]
fn a_hundred_pull_requests_on_the_commit_are_refused() {
    let mut fake = FakeGitHub::default();
    let items: Vec<(u64, &str, &str)> = (1..=100).map(|n| (n, "feature/x", PR_HEAD)).collect();
    pulls(&mut fake, &items);
    let error = check(&fake).err().unwrap_or_default();
    assert!(
        error.contains("100 or more pull requests") && error.contains(VERIFIED),
        "{error}"
    );
    pulls(&mut fake, &items[..99]);
    assert_eq!(check(&fake), Ok(()));
}

#[test]
fn an_api_error_fails_closed() {
    let fake = FakeGitHub::default();
    assert!(check(&fake).is_err());

    let mut missing_compare = FakeGitHub::default();
    pulls(&mut missing_compare, &[(7, "release-plz-2026", PR_HEAD)]);
    commits(&mut missing_compare, 7, &[PR_HEAD.to_owned()]);
    assert!(check(&missing_compare).is_err());

    let mut missing_commits = FakeGitHub::default();
    pulls(&mut missing_commits, &[(7, "release-plz-2026", VERIFIED)]);
    assert!(check(&missing_commits).is_err());

    let mut valid = FakeGitHub::default();
    pulls(&mut valid, &[(7, "release-plz-2026", VERIFIED)]);
    commits(&mut valid, 7, &[VERIFIED.to_owned()]);
    assert_eq!(check(&valid), Ok(()));

    let mut missing_repo = FakeGitHub::default();
    pulls(&mut missing_repo, &[(7, "release-plz-2026", VERIFIED)]);
    commits(&mut missing_repo, 7, &[VERIFIED.to_owned()]);
    missing_repo.missing(repo_path(&repo()));
    let error = check(&missing_repo).err().unwrap_or_default();
    assert!(
        error.contains("/repos/tailrocks/velnor-new") && error.contains("404"),
        "{error}"
    );

    let mut missing_bot = FakeGitHub::default();
    pulls(&mut missing_bot, &[(7, "release-plz-2026", VERIFIED)]);
    commits(&mut missing_bot, 7, &[VERIFIED.to_owned()]);
    missing_bot.missing(BOT_PATH.to_owned());
    let error = check(&missing_bot).err().unwrap_or_default();
    assert!(error.contains(BOT_PATH) && error.contains("404"), "{error}");
}

#[test]
fn a_sha_that_is_not_forty_lowercase_hex_digits_is_refused() {
    let fake = FakeGitHub::default();
    assert!(
        check_release_source(&fake, &repo(), "main", &["release-plz-".to_owned()], APP).is_err()
    );
}
