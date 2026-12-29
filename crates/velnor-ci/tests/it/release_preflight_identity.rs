// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};
use velnor_ci::github::{compare_path, pull_commits_path, repo_path};

use crate::release_preflight::{
    BOT_PATH, PR_HEAD, VERIFIED, check, check_pull, pull, respond_pulls,
};
use crate::support::{FakeGitHub, repo};

#[test]
fn api_supplied_commit_shas_are_escaped_in_errors() {
    let mut fake = FakeGitHub::default();
    respond_pulls(&mut fake, &[pull(7, "release-plz-2026", PR_HEAD)]);
    let hostile = "deadbeef\u{1b}[31m\nforged";
    fake.respond(
        pull_commits_path(&repo(), 7),
        &json!([{"sha": hostile}]).to_string(),
    );
    fake.respond(
        compare_path(&repo(), hostile, VERIFIED),
        r#"{"status":"ahead"}"#,
    );
    let error = check(&fake).err().unwrap_or_default();
    assert!(error.contains("deadbeef\\u{1b}[31m\\nforged"), "{error:?}");
    assert!(
        !error.contains('\u{1b}') && !error.contains('\n'),
        "{error:?}"
    );
}

#[test]
fn api_supplied_repository_names_are_escaped_in_errors() {
    let mut fork = pull(7, "release-plz-2026", PR_HEAD);
    fork["head"]["repo"] = json!({"id": 8, "full_name": "attacker/\u{1b}[31mred\nforged"});
    let error = check_pull(fork).err().unwrap_or_default();
    assert!(
        error.contains("attacker/\\u{1b}[31mred\\nforged"),
        "{error:?}"
    );
    assert!(
        !error.contains('\u{1b}') && !error.contains('\n'),
        "{error:?}"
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
            "the account for release App",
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

#[test]
fn a_malformed_app_slug_is_refused_before_any_github_call() {
    for app in ["Velnor-Release", "GitHub-Actions", ""] {
        let fake = FakeGitHub::default();
        let error = velnor_ci::release_preflight::check_release_source(
            &fake,
            &repo(),
            VERIFIED,
            &["release-plz-".to_owned()],
            app,
        )
        .err()
        .map_or_default(|error| error.to_string());
        assert!(
            error.contains("lowercase GitHub App slug") || error.contains("shared bot"),
            "{app}: {error}"
        );
        assert!(fake.requests().is_empty(), "{app}: GitHub was called");
    }
}
