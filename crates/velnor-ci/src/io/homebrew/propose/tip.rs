// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cmp::Ordering;

use velnor_release::Channel;
use velnor_release::homebrew::{
    Decision, Existing, FormulaVersion, HomebrewTarget, MAX_FORMULA_BYTES, compare_formula_versions,
};

use super::context::ProposeContext;
use super::git_ops::{ls_remote_ref, show_blob_limited, tree_entry, validate_remote_branch_commit};
use super::pull::{ApiPull, lookup_open_pull};
use crate::error::CiError;
use crate::homebrew_propose::{
    BotIdentity, CandidateFile, FormulaBranch, ProposalTarget, check_ordering,
};

pub(super) struct BranchPlan {
    pub(super) need_push: bool,
    pub(super) reusable_sha: Option<String>,
    pub(super) expected_lease: String,
    pub(super) existing_pr: Option<ApiPull>,
}

pub(super) enum PullPlan {
    Unchanged,
    Skipped(FormulaVersion),
    Propose(BranchPlan),
}

enum TipState {
    Proceed,
    Unchanged,
    SkipOlderPreview(FormulaVersion),
}

fn classify_tip_blob(
    ctx: &ProposeContext,
    candidate: &CandidateFile<'_>,
    tip_sha: &str,
) -> Result<Existing, CiError> {
    match show_blob_limited(ctx, tip_sha, &candidate.path, MAX_FORMULA_BYTES as u64)? {
        None => Ok(Existing::Absent),
        Some(bytes) => {
            let text = String::from_utf8(bytes).map_err(|_| {
                CiError::new(format!("{} at {tip_sha} is not UTF-8", candidate.path))
            })?;
            candidate
                .target
                .classify(&text)
                .map_err(|error| CiError::new(error.to_string()))
        }
    }
}

fn newer_preview_at_tip(
    tip_existing: &Existing,
    candidate: &CandidateFile<'_>,
) -> Option<FormulaVersion> {
    if candidate.target.channel() != Channel::Preview {
        return None;
    }
    let Existing::Present(existing_identity, _) = tip_existing else {
        return None;
    };
    if existing_identity.channel != Channel::Preview {
        return None;
    }
    let ordering = compare_formula_versions(
        &candidate.target,
        &existing_identity.identity.version,
        &candidate.identity.version,
    )
    .ok()?;
    (ordering == Ordering::Greater).then(|| existing_identity.identity.version.clone())
}

fn check_tip_candidate(
    ctx: &ProposeContext,
    candidate: &CandidateFile<'_>,
    head_sha: &str,
    tip_sha: &str,
) -> Result<TipState, CiError> {
    let label = candidate.target.kind().label();
    let name = candidate.target.name();
    let blob_raw = ctx.git(
        &["hash-object", "--stdin"],
        None,
        false,
        Some(&candidate.bytes),
        None,
    )?;
    let blob_sha = std::str::from_utf8(&blob_raw)
        .map_err(|_| CiError::new("non-UTF-8 hash-object output"))?
        .trim()
        .to_owned();
    let tip_entry = tree_entry(ctx, tip_sha, &candidate.path)?;
    if tip_entry
        .as_ref()
        .is_some_and(|(mode, oid)| mode == "100644" && oid == &blob_sha)
    {
        return Ok(TipState::Unchanged);
    }
    if tree_entry(ctx, head_sha, &candidate.path)? != tip_entry {
        if candidate.target.channel() == Channel::Preview
            && let Ok(tip_existing) = classify_tip_blob(ctx, candidate, tip_sha)
            && let Some(served) = newer_preview_at_tip(&tip_existing, candidate)
        {
            return Ok(TipState::SkipOlderPreview(served));
        }
        return Err(CiError::new(format!(
            "tap {label} {name} changed since the update; start a new update"
        )));
    }
    let tip_existing = classify_tip_blob(ctx, candidate, tip_sha)?;
    if let Some(served) = newer_preview_at_tip(&tip_existing, candidate) {
        return Ok(TipState::SkipOlderPreview(served));
    }
    match check_ordering(
        &tip_existing,
        &candidate.text,
        &candidate.target,
        &candidate.identity.version,
    )? {
        Decision::Write => Ok(TipState::Proceed),
        Decision::Unchanged => Ok(TipState::Unchanged),
    }
}

pub(super) fn plan_branch_and_pull(
    ctx: &ProposeContext,
    candidate: &CandidateFile<'_>,
    verified_ref: &FormulaBranch,
    head_sha: &str,
    tip_sha: &str,
    default_branch: &str,
    bot: &BotIdentity,
) -> Result<PullPlan, CiError> {
    match check_tip_candidate(ctx, candidate, head_sha, tip_sha)? {
        TipState::Proceed => {}
        TipState::Unchanged => return Ok(PullPlan::Unchanged),
        TipState::SkipOlderPreview(served) => return Ok(PullPlan::Skipped(served)),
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
            &candidate.target,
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
    Ok(PullPlan::Propose(BranchPlan {
        need_push,
        reusable_sha,
        expected_lease,
        existing_pr,
    }))
}
