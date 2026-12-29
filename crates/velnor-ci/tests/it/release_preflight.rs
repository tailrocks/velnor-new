// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_ci::github::{commit_pulls_path, compare_path, pull_commits_path, repo_path};
use velnor_ci::release_preflight::check_release_source;

use crate::support::{FakeGitHub, repo};

const VERIFIED: &str = "1111111111111111111111111111111111111111";
const PR_HEAD: &str = "2222222222222222222222222222222222222222";
const THIRTIETH: &str = "3333333333333333333333333333333333333333";
const UNPAGED: &str = "/repos/tailrocks/velnor-new/pulls/7/commits";
const APP: &str = "velnor-release";
const BOT_PATH: &str = "/users/velnor-release%5Bbot%5D";
const REFUSAL: &str = "release PRs must be squash-merged (or merged through a merge queue with squash) so the tag names the verified commit";

fn identity(fake: &mut FakeGitHub) {
    fake.respond(repo_path(&repo()), r#"{"id":7,"default_branch":"main"}"#);
    fake.respond(
        BOT_PATH.to_owned(),
        r#"{"id":42,"login":"velnor-release[bot]","type":"Bot"}"#,
    );
}

fn pull(number: u64, branch: &str, sha: &str) -> Value {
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

fn respond_pulls(fake: &mut FakeGitHub, items: &[Value]) {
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

fn check_pull(pull: Value) -> Result<(), String> {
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

fn check(fake: &FakeGitHub) -> Result<(), String> {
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

    let mut missing_repo = FakeGitHub::default();
    pulls(&mut missing_repo, &[(7, "release-plz-2026", PR_HEAD)]);
    missing_repo.missing(repo_path(&repo()));
    assert!(check(&missing_repo).is_err());

    let mut missing_bot = FakeGitHub::default();
    pulls(&mut missing_bot, &[(7, "release-plz-2026", PR_HEAD)]);
    missing_bot.missing(BOT_PATH.to_owned());
    assert!(check(&missing_bot).is_err());
}

#[test]
fn a_sha_that_is_not_forty_lowercase_hex_digits_is_refused() {
    let fake = FakeGitHub::default();
    assert!(
        check_release_source(&fake, &repo(), "main", &["release-plz-".to_owned()], APP).is_err()
    );
}

#[test]
fn a_release_pr_from_a_fork_is_refused() {
    let mut fork = pull(7, "release-plz-2026", PR_HEAD);
    fork["head"]["repo"] = json!({"id": 8, "full_name": "attacker/velnor-new"});
    let error = check_pull(fork).err().unwrap_or_default();
    assert!(
        error.contains("#7")
            && error.contains("attacker/velnor-new")
            && error.contains("not from this repository"),
        "{error}"
    );
}

#[test]
fn a_release_pr_targeting_another_repository_is_refused() {
    let mut target = pull(7, "release-plz-2026", PR_HEAD);
    target["base"]["repo"] = json!({"id": 8, "full_name": "attacker/velnor-new"});
    let error = check_pull(target).err().unwrap_or_default();
    assert!(
        error.contains("#7")
            && error.contains("attacker/velnor-new")
            && error.contains("not this repository"),
        "{error}"
    );
}

#[test]
fn a_release_pr_targeting_a_non_default_branch_is_refused() {
    let mut branch = pull(7, "release-plz-2026", PR_HEAD);
    branch["base"]["ref"] = json!("develop");
    let error = check_pull(branch).err().unwrap_or_default();
    assert!(
        error.contains("#7")
            && error.contains("targets branch develop")
            && error.contains("default branch main"),
        "{error}"
    );
}

#[test]
fn a_release_pr_opened_by_a_human_is_refused() {
    let mut human = pull(7, "release-plz-2026", PR_HEAD);
    human["user"] = json!({"id": 9, "login": "alice", "type": "User"});
    let error = check_pull(human).err().unwrap_or_default();
    assert!(
        error.contains("#7")
            && error.contains("opened by alice (account id 9)")
            && error.contains("account id 42"),
        "{error}"
    );
}

#[test]
fn a_release_pr_with_the_bot_login_but_another_account_id_is_refused() {
    let mut impostor = pull(7, "release-plz-2026", PR_HEAD);
    impostor["user"]["id"] = json!(43);
    let error = check_pull(impostor).err().unwrap_or_default();
    assert!(
        error.contains("opened by velnor-release[bot] (account id 43)")
            && error.contains("account id 42"),
        "{error}"
    );
}

#[test]
fn a_release_pr_without_an_author_is_refused() {
    for field in [None, Some(Value::Null)] {
        let mut pull = pull(7, "release-plz-2026", PR_HEAD);
        match field {
            None => {
                pull.as_object_mut()
                    .unwrap_or_else(|| unreachable!("pull request object"))
                    .remove("user");
            }
            Some(value) => pull["user"] = value,
        }
        let error = check_pull(pull).err().unwrap_or_default();
        assert!(
            error.contains("#7")
                && error.contains("names no author")
                && error.contains("account id 42"),
            "{error}"
        );
    }
}

#[test]
fn an_unmerged_release_pr_is_refused() {
    for timestamp in [Value::Null, json!("")] {
        let mut unmerged = pull(7, "release-plz-2026", PR_HEAD);
        unmerged["merged_at"] = timestamp;
        let error = check_pull(unmerged).err().unwrap_or_default();
        assert!(
            error.contains("#7") && error.contains("is not merged"),
            "{error}"
        );
    }
}

#[test]
fn a_release_pr_merged_as_another_commit_is_refused() {
    let mut other = pull(7, "release-plz-2026", PR_HEAD);
    other["merge_commit_sha"] = json!(PR_HEAD);
    let error = check_pull(other).err().unwrap_or_default();
    assert!(
        error.contains("#7")
            && error.contains(PR_HEAD)
            && error.contains("not as the verified commit")
            && error.contains(VERIFIED),
        "{error}"
    );
}

#[test]
fn a_release_pr_without_a_merge_commit_is_refused() {
    for field in [None, Some(Value::Null)] {
        let mut pull = pull(7, "release-plz-2026", PR_HEAD);
        match field {
            None => {
                pull.as_object_mut()
                    .unwrap_or_else(|| unreachable!("pull request object"))
                    .remove("merge_commit_sha");
            }
            Some(value) => pull["merge_commit_sha"] = value,
        }
        let error = check_pull(pull).err().unwrap_or_default();
        assert!(
            error.contains("#7") && error.contains("no merge commit") && error.contains(VERIFIED),
            "{error}"
        );
    }
}

#[test]
fn a_release_pr_without_a_head_repository_is_refused() {
    for field in [None, Some(Value::Null)] {
        let mut pull = pull(7, "release-plz-2026", PR_HEAD);
        match field {
            None => {
                pull["head"]
                    .as_object_mut()
                    .unwrap_or_else(|| unreachable!("head object"))
                    .remove("repo");
            }
            Some(value) => pull["head"]["repo"] = value,
        }
        let error = check_pull(pull).err().unwrap_or_default();
        assert!(
            error.contains("#7")
                && error.contains("a repository the GitHub API did not name")
                && error.contains("not from this repository"),
            "{error}"
        );
    }
}

#[test]
fn a_release_pr_without_a_base_repository_is_refused() {
    for field in [None, Some(Value::Null)] {
        let mut pull = pull(7, "release-plz-2026", PR_HEAD);
        match field {
            None => {
                pull["base"]
                    .as_object_mut()
                    .unwrap_or_else(|| unreachable!("base object"))
                    .remove("repo");
            }
            Some(value) => pull["base"]["repo"] = value,
        }
        let error = check_pull(pull).err().unwrap_or_default();
        assert!(
            error.contains("#7")
                && error.contains("a repository the GitHub API did not name")
                && error.contains("not this repository"),
            "{error}"
        );
    }
}

#[test]
fn an_account_that_is_not_the_app_bot_is_refused() {
    for (bot, needle) in [
        (
            r#"{"id":42,"login":"velnor-release[bot]","type":"User"}"#,
            "not the App bot account",
        ),
        (
            r#"{"id":42,"login":"attacker","type":"Bot"}"#,
            "not the App bot account",
        ),
        (
            r#"{"id":0,"login":"velnor-release[bot]","type":"Bot"}"#,
            "account id 0",
        ),
    ] {
        let mut fake = FakeGitHub::default();
        respond_pulls(&mut fake, &[pull(7, "release-plz-2026", PR_HEAD)]);
        fake.respond(BOT_PATH.to_owned(), bot);
        let error = check(&fake).err().unwrap_or_default();
        assert!(error.contains(needle), "{error}");
    }
}

#[test]
fn a_repository_without_an_id_or_default_branch_is_refused() {
    for repository in [
        r#"{"id":0,"default_branch":"main"}"#,
        r#"{"id":7,"default_branch":""}"#,
    ] {
        let mut fake = FakeGitHub::default();
        respond_pulls(&mut fake, &[pull(7, "release-plz-2026", PR_HEAD)]);
        fake.respond(repo_path(&repo()), repository);
        let error = check(&fake).err().unwrap_or_default();
        assert!(
            error.contains("no id or default branch for tailrocks/velnor-new"),
            "{error}"
        );
    }
}
