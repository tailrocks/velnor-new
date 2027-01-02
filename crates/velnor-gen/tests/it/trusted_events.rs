// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_test_support::gh_expr::{Value, evaluate};

pub(crate) const REPOSITORY: &str = "owner/repo";
pub(crate) const FORK: &str = "stranger/repo";
const DEFAULT_BRANCH: &str = "main";

pub(crate) struct Event {
    pub(crate) name: &'static str,
    pub(crate) git_ref: &'static str,
    pub(crate) head_repository: Option<&'static str>,
    pub(crate) default_branch: Option<&'static str>,
    pub(crate) ref_protected: bool,
    pub(crate) fork_run: bool,
    pub(crate) merge_group_head_ref: Option<&'static str>,
    pub(crate) merge_group_head_sha: Option<&'static str>,
    pub(crate) sha: Option<&'static str>,
}

pub(crate) const REPOSITORY_ID: &str = "1";
const HEAD_SHA: &str = "1111111111111111111111111111111111111111";
const MERGE_GROUP_HEAD_REF: &str =
    "refs/heads/gh-readonly-queue/main/pr-7-2222222222222222222222222222222222222222";

impl Event {
    pub(crate) const fn run_head_repository_id(&self) -> &'static str {
        if self.fork_run { "2" } else { REPOSITORY_ID }
    }
}

const fn event(name: &'static str, git_ref: &'static str) -> Event {
    Event {
        name,
        git_ref,
        head_repository: None,
        default_branch: Some(DEFAULT_BRANCH),
        ref_protected: true,
        fork_run: false,
        merge_group_head_ref: None,
        merge_group_head_sha: None,
        sha: None,
    }
}

const fn unprotected(name: &'static str, git_ref: &'static str) -> Event {
    Event {
        ref_protected: false,
        ..event(name, git_ref)
    }
}

const fn bare(name: &'static str, git_ref: &'static str) -> Event {
    Event {
        name,
        git_ref,
        head_repository: None,
        default_branch: None,
        ref_protected: true,
        fork_run: false,
        merge_group_head_ref: None,
        merge_group_head_sha: None,
        sha: None,
    }
}

const fn fork_run(name: &'static str, git_ref: &'static str) -> Event {
    Event {
        fork_run: true,
        ..event(name, git_ref)
    }
}

const fn pull(name: &'static str, git_ref: &'static str, head: &'static str) -> Event {
    Event {
        name,
        git_ref,
        head_repository: Some(head),
        default_branch: Some(DEFAULT_BRANCH),
        ref_protected: true,
        fork_run: false,
        merge_group_head_ref: None,
        merge_group_head_sha: None,
        sha: None,
    }
}

pub(crate) const TRUSTED: &str = "trusted";
pub(crate) const NORMAL: &str = "normal";
pub(crate) const FORK_RUNNER: &str = "fork";

pub(crate) fn events() -> Vec<(Event, &'static str)> {
    vec![
        (event("push", "refs/heads/main"), TRUSTED),
        (event("push", "refs/heads/feature"), NORMAL),
        (unprotected("push", "refs/heads/MAIN"), NORMAL),
        (unprotected("push", "refs/heads/main"), NORMAL),
        (unprotected("schedule", "refs/heads/main"), NORMAL),
        (unprotected("workflow_dispatch", "refs/heads/main"), NORMAL),
        (event("push", "refs/tags/v1.0.0"), NORMAL),
        (event("schedule", "refs/heads/main"), TRUSTED),
        (bare("schedule", "refs/heads/main"), NORMAL),
        (bare("push", "refs/heads/main"), NORMAL),
        (bare("workflow_dispatch", "refs/heads/main"), NORMAL),
        (event("schedule", "refs/heads/feature"), NORMAL),
        (event("workflow_dispatch", "refs/heads/main"), TRUSTED),
        (event("workflow_dispatch", "refs/heads/feature"), NORMAL),
        (
            pull("pull_request", "refs/pull/7/merge", REPOSITORY),
            NORMAL,
        ),
        (pull("pull_request", "refs/pull/7/merge", FORK), FORK_RUNNER),
        (
            pull("pull_request_target", "refs/heads/main", REPOSITORY),
            NORMAL,
        ),
        (
            pull("pull_request_target", "refs/heads/main", FORK),
            FORK_RUNNER,
        ),
        (
            pull("pull_request_review", "refs/pull/7/merge", REPOSITORY),
            NORMAL,
        ),
        (
            event("merge_group", MERGE_GROUP_HEAD_REF),
            NORMAL,
        ),
        (
            Event {
                merge_group_head_ref: Some("refs/heads/feature"),
                ..event("merge_group", "refs/heads/feature")
            },
            FORK_RUNNER,
        ),
        (
            Event {
                merge_group_head_ref: Some("refs/heads/gh-readonly-queue/main/pr-7-other"),
                ..event("merge_group", MERGE_GROUP_HEAD_REF)
            },
            FORK_RUNNER,
        ),
        (
            Event {
                sha: Some("3333333333333333333333333333333333333333"),
                ..event("merge_group", MERGE_GROUP_HEAD_REF)
            },
            FORK_RUNNER,
        ),
        (event("workflow_run", "refs/heads/main"), NORMAL),
        (fork_run("workflow_run", "refs/heads/main"), FORK_RUNNER),
        (event("issue_comment", "refs/heads/main"), NORMAL),
        (event("repository_dispatch", "refs/heads/main"), NORMAL),
        (event("release", "refs/heads/main"), NORMAL),
    ]
}

pub(crate) fn runs_on(
    expression: &str,
    event: &Event,
    matrix: &[(&str, &str)],
) -> Result<String, String> {
    let resolve = |name: &str| -> Result<Value, String> {
        let text = |value: &str| Ok(Value::Str(value.to_owned()));
        match name {
            "github.event_name" => text(event.name),
            "github.ref" => text(event.git_ref),
            "github.event.merge_group.head_ref" => {
                text(event.merge_group_head_ref.unwrap_or(event.git_ref))
            }
            "github.event.merge_group.head_sha" => {
                text(event.merge_group_head_sha.unwrap_or(HEAD_SHA))
            }
            "github.ref_protected" => Ok(Value::Bool(event.ref_protected)),
            "github.repository" => text(REPOSITORY),
            "github.event.repository.id" => text(REPOSITORY_ID),
            "github.event.workflow_run.head_repository.id" => text(event.run_head_repository_id()),
            "github.sha" => text(event.sha.unwrap_or(HEAD_SHA)),
            "github.event.repository.default_branch" => Ok(event
                .default_branch
                .map_or(Value::Null, |branch| Value::Str(branch.to_owned()))),
            "github.event.pull_request.head.repo.full_name" => Ok(event
                .head_repository
                .map_or(Value::Null, |head| Value::Str(head.to_owned()))),
            other => match other.strip_prefix("matrix.") {
                Some(axis) => matrix.iter().find(|(key, _)| *key == axis).map_or_else(
                    || Err(format!("no matrix.{axis}")),
                    |(_, value)| text(value),
                ),
                None => Err(format!("unknown context {other}")),
            },
        }
    };
    Ok(evaluate(expression, &resolve)?.text())
}
