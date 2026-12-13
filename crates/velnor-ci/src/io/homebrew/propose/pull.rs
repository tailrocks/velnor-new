// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use serde::Deserialize;
use velnor_release::homebrew::Decision;

use super::context::ProposeContext;
use super::git_ops::{check_tip_candidate, ls_remote_ref, validate_remote_branch_commit};
use crate::error::CiError;
use crate::github::{ApiRepo, encode};
use crate::homebrew_propose::{
    BotIdentity, CandidateFile, DISABLE_AUTO_MERGE_MUTATION, ENABLE_AUTO_MERGE_MUTATION,
    FormulaBranch, GraphqlPullState, MERGE_PULL_REQUEST_MUTATION, PULL_GRAPHQL_QUERY,
    check_ordering, parse_pull_graphql, require_mutation_field,
};

const GRAPHQL_SETTLE_DELAYS_MS: &[u64] = &[25, 50, 100, 250, 500, 1000, 2000];

#[derive(Deserialize)]
struct ApiUser {
    id: u64,
    login: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
pub(super) struct ApiPull {
    pub(super) number: u64,
    pub(super) title: String,
    pub(super) body: Option<String>,
    user: ApiPullUser,
    head: ApiPullRef,
    base: ApiPullBase,
}

#[derive(Deserialize)]
struct ApiPullUser {
    login: String,
}

#[derive(Deserialize)]
struct ApiPullRef {
    #[serde(rename = "ref")]
    name: String,
    sha: String,
    repo: Option<ApiPullRepo>,
}

#[derive(Deserialize)]
struct ApiPullRepo {
    full_name: String,
}

#[derive(Deserialize)]
struct ApiPullBase {
    #[serde(rename = "ref")]
    name: String,
}

#[derive(Deserialize)]
struct CreatedPull {
    number: u64,
    head: CreatedPullHead,
}

#[derive(Deserialize)]
struct CreatedPullHead {
    sha: String,
}

pub(super) struct BranchPlan {
    pub(super) need_push: bool,
    pub(super) reusable_sha: Option<String>,
    pub(super) expected_lease: String,
    pub(super) existing_pr: Option<ApiPull>,
}

pub(super) fn fetch_bot_identity(ctx: &ProposeContext, slug: &str) -> Result<BotIdentity, CiError> {
    let path = format!("/users/{slug}%5Bbot%5D");
    let bytes = ctx.github.strict_get(&path)?;
    let user: ApiUser = serde_json::from_slice(&bytes).map_err(|error| {
        CiError::new(ctx.redact(&format!("GET {path} is not readable: {error}")))
    })?;
    let expected_login = format!("{slug}[bot]");
    if user.kind != "Bot" || user.login != expected_login || user.id == 0 {
        return Err(CiError::new(format!(
            "bot identity for {slug} did not match {expected_login}"
        )));
    }
    Ok(BotIdentity {
        slug: slug.to_owned(),
        id: user.id,
    })
}

pub(super) fn fetch_default_branch(ctx: &ProposeContext) -> Result<String, CiError> {
    let path = format!("/repos/{}", ctx.tap);
    let bytes = ctx.github.strict_get(&path)?;
    let repo: ApiRepo = serde_json::from_slice(&bytes).map_err(|error| {
        CiError::new(ctx.redact(&format!("GET {path} is not readable: {error}")))
    })?;
    if repo.default_branch.is_empty() {
        return Err(CiError::new(format!(
            "GET {path} returned empty default_branch"
        )));
    }
    Ok(repo.default_branch)
}

fn lookup_open_pull(
    ctx: &ProposeContext,
    branch: &FormulaBranch,
    expected_sha: Option<&str>,
    default_branch: &str,
    bot: &BotIdentity,
) -> Result<Option<ApiPull>, CiError> {
    let head_param = encode(&format!("{}:{}", ctx.tap.owner(), branch.branch_name()));
    let path = format!(
        "/repos/{}/pulls?state=open&head={head_param}&per_page=2",
        ctx.tap
    );
    let bytes = ctx.github.strict_get(&path)?;
    let pulls: Vec<ApiPull> = serde_json::from_slice(&bytes).map_err(|error| {
        CiError::new(ctx.redact(&format!("GET {path} is not readable: {error}")))
    })?;
    if pulls.is_empty() {
        return Ok(None);
    }
    let unexpected = || {
        CiError::new(format!(
            "{} has an unexpected open pull request",
            branch.branch_name()
        ))
    };
    let Some(expected_sha) = expected_sha else {
        return Err(unexpected());
    };
    if pulls.len() > 1 {
        return Err(unexpected());
    }
    let pull = pulls.into_iter().next().ok_or_else(unexpected)?;
    let expected_repo = ctx.tap.to_string();
    let repo_ok = pull
        .head
        .repo
        .as_ref()
        .is_some_and(|repo| repo.full_name.eq_ignore_ascii_case(&expected_repo));
    if !repo_ok
        || pull.head.name != branch.branch_name()
        || pull.head.sha != expected_sha
        || pull.base.name != default_branch
        || pull.user.login != bot.login()
    {
        return Err(unexpected());
    }
    Ok(Some(pull))
}

pub(super) fn query_graphql_pull(
    ctx: &ProposeContext,
    number: u64,
) -> Result<GraphqlPullState, CiError> {
    let response = ctx.github.strict_graphql(
        PULL_GRAPHQL_QUERY,
        &serde_json::json!({
            "owner": ctx.tap.owner(),
            "repo": ctx.tap.name(),
            "number": number,
        }),
    )?;
    parse_pull_graphql(&response)
}

fn poll_settled_pull(
    ctx: &ProposeContext,
    verified_ref: &FormulaBranch,
    pr_number: u64,
    target_sha: &str,
) -> Result<GraphqlPullState, CiError> {
    let mut gql = query_graphql_pull(ctx, pr_number)?;
    for delay_ms in GRAPHQL_SETTLE_DELAYS_MS {
        if gql.head_ref_oid == target_sha && gql.merge_state_status != "UNKNOWN" {
            return Ok(gql);
        }
        std::thread::sleep(Duration::from_millis(*delay_ms));
        gql = query_graphql_pull(ctx, pr_number)?;
    }
    if gql.head_ref_oid != target_sha {
        return Err(CiError::new(format!(
            "{} pull request head {} did not match {target_sha}",
            verified_ref.branch_name(),
            gql.head_ref_oid
        )));
    }
    Ok(gql)
}

pub(super) fn disable_auto_merge(ctx: &ProposeContext, pull_id: &str) -> Result<(), CiError> {
    let response = ctx.github.strict_graphql(
        DISABLE_AUTO_MERGE_MUTATION,
        &serde_json::json!({ "pullRequestId": pull_id }),
    )?;
    require_mutation_field(&response, "/data/disablePullRequestAutoMerge")
}

fn enable_auto_merge(
    ctx: &ProposeContext,
    pull_id: &str,
    headline: &str,
    trailer: &str,
    target_sha: &str,
) -> Result<(), CiError> {
    let response = ctx.github.strict_graphql(
        ENABLE_AUTO_MERGE_MUTATION,
        &serde_json::json!({
            "pullRequestId": pull_id,
            "commitHeadline": headline,
            "commitBody": trailer,
            "expectedHeadOid": target_sha,
        }),
    )?;
    require_mutation_field(&response, "/data/enablePullRequestAutoMerge/pullRequest/id")
}

fn merge_directly(
    ctx: &ProposeContext,
    pull_id: &str,
    headline: &str,
    trailer: &str,
    target_sha: &str,
) -> Result<(), CiError> {
    let response = ctx.github.strict_graphql(
        MERGE_PULL_REQUEST_MUTATION,
        &serde_json::json!({
            "pullRequestId": pull_id,
            "commitHeadline": headline,
            "commitBody": trailer,
            "expectedHeadOid": target_sha,
        }),
    )?;
    require_mutation_field(&response, "/data/mergePullRequest/pullRequest/id")?;
    if response
        .pointer("/data/mergePullRequest/pullRequest/merged")
        .and_then(serde_json::Value::as_bool)
        != Some(true)
    {
        return Err(CiError::new(
            "GraphQL mergePullRequest did not merge pull request",
        ));
    }
    Ok(())
}

pub(super) fn plan_branch_and_pull(
    ctx: &ProposeContext,
    candidate: &CandidateFile<'_>,
    verified_ref: &FormulaBranch,
    head_sha: &str,
    tip_sha: &str,
    default_branch: &str,
    bot: &BotIdentity,
) -> Result<Option<BranchPlan>, CiError> {
    if !check_tip_candidate(ctx, candidate, head_sha, tip_sha)? {
        return Ok(None);
    }
    let remote_sha = ls_remote_ref(ctx, verified_ref.as_ref_name())?;
    let mut need_push = true;
    let mut reusable_sha = None;
    let expected_lease = if let Some(sha) = &remote_sha {
        ctx.git(
            &[
                "fetch",
                "--no-tags",
                "--quiet",
                &ctx.remote,
                verified_ref.as_ref_name(),
            ],
            None,
            true,
            None,
            None,
        )?;
        let (remote_existing, parent_sha) =
            validate_remote_branch_commit(ctx, candidate, sha, tip_sha, bot)?;
        let decision = check_ordering(
            &remote_existing,
            &candidate.text,
            candidate.formula,
            &candidate.identity.version,
        )?;
        if decision == Decision::Unchanged && parent_sha == tip_sha {
            need_push = false;
            reusable_sha = Some(sha.clone());
        }
        sha.clone()
    } else {
        String::new()
    };
    let existing_pr = lookup_open_pull(
        ctx,
        verified_ref,
        remote_sha.as_deref(),
        default_branch,
        bot,
    )?;
    Ok(Some(BranchPlan {
        need_push,
        reusable_sha,
        expected_lease,
        existing_pr,
    }))
}

pub(super) fn reconcile_pull_metadata(
    ctx: &ProposeContext,
    existing_pr: Option<ApiPull>,
    verified_ref: &FormulaBranch,
    default_branch: &str,
    target_sha: &str,
    headline: &str,
    body_text: &str,
) -> Result<(u64, bool), CiError> {
    match existing_pr {
        None => {
            let payload = serde_json::json!({
                "title": headline,
                "head": verified_ref.branch_name(),
                "base": default_branch,
                "body": body_text,
            })
            .to_string();
            let path = format!("/repos/{}/pulls", ctx.tap);
            let bytes = ctx.github.strict_post(&path, &payload, 201)?;
            let created: CreatedPull = serde_json::from_slice(&bytes).map_err(|error| {
                CiError::new(ctx.redact(&format!("POST {path} is not readable: {error}")))
            })?;
            if created.head.sha != target_sha || created.number == 0 {
                return Err(CiError::new(format!(
                    "{} created pull request with unexpected head",
                    verified_ref.branch_name()
                )));
            }
            Ok((created.number, true))
        }
        Some(pull) => {
            if pull.title != headline || pull.body.as_deref() != Some(body_text) {
                let payload = serde_json::json!({
                    "title": headline,
                    "body": body_text,
                })
                .to_string();
                let path = format!("/repos/{}/pulls/{}", ctx.tap, pull.number);
                ctx.github.strict_patch(&path, &payload)?;
                return Ok((pull.number, true));
            }
            Ok((pull.number, false))
        }
    }
}

pub(super) fn reconcile_auto_merge(
    ctx: &ProposeContext,
    verified_ref: &FormulaBranch,
    pr_number: u64,
    headline: &str,
    trailer: &str,
    target_sha: &str,
    already_mutated: bool,
) -> Result<bool, CiError> {
    let mut mutated = already_mutated;
    let mut gql = poll_settled_pull(ctx, verified_ref, pr_number, target_sha)?;
    if gql.auto_merge_request.is_some() && !gql.matches_request(headline, trailer) {
        disable_auto_merge(ctx, &gql.id)?;
        gql.auto_merge_request = None;
        mutated = true;
    }
    if gql.merge_state_status == "CLEAN" {
        merge_directly(ctx, &gql.id, headline, trailer, target_sha)?;
        return Ok(true);
    }
    if gql.matches_request(headline, trailer) {
        return Ok(mutated);
    }
    if let Err(enable_error) = enable_auto_merge(ctx, &gql.id, headline, trailer, target_sha) {
        let fresh = poll_settled_pull(ctx, verified_ref, pr_number, target_sha)?;
        if fresh.head_ref_oid == target_sha && fresh.merge_state_status == "CLEAN" {
            merge_directly(ctx, &fresh.id, headline, trailer, target_sha)?;
        } else {
            return Err(enable_error);
        }
    }
    Ok(true)
}
