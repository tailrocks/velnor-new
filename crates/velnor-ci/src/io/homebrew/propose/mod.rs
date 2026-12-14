// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod candidate_dir;
mod context;
mod git_ops;
mod pull;
mod tip;

use std::fmt::Write as _;
use std::io::Write as _;

use velnor_release::homebrew::FormulaVersion;

use crate::cli::ProposeArgs;
use crate::error::CiError;
use crate::homebrew_propose::{
    BotIdentity, CandidateFile, FormulaBranch, mask_lines, pr_body, pr_url,
    validate_candidate_entries,
};
use candidate_dir::read_candidate_directory;
use context::ProposeContext;
use git_ops::{check_snapshot_stability, is_ancestor, push_proposal_branch, read_tracked_config};
use pull::{
    disable_auto_merge, fetch_bot_identity, fetch_default_branch, query_graphql_pull,
    reconcile_auto_merge, reconcile_pull_metadata,
};
use tip::{PullPlan, plan_branch_and_pull};

enum FormulaOutcome {
    Proposed {
        version: FormulaVersion,
        url: String,
        head_sha: String,
    },
    Unchanged,
    Skipped {
        tag: String,
        existing: FormulaVersion,
    },
}

fn emit_masks_if_actions(ctx: &ProposeContext) -> Result<(), CiError> {
    if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true") {
        let masks = mask_lines(&ctx.token, &ctx.extraheader_encoded);
        std::io::stdout()
            .write_all(masks.as_bytes())
            .map_err(|error| CiError::new(format!("cannot write masks: {error}")))?;
        let _ = std::io::stdout().flush();
    }
    Ok(())
}

fn fetch_tap_tip(
    ctx: &ProposeContext,
    head_sha: &str,
    default_branch: &str,
) -> Result<String, CiError> {
    let default_ref = format!("refs/heads/{default_branch}");
    let shallow_raw = ctx.git(
        &["rev-parse", "--is-shallow-repository"],
        None,
        false,
        None,
        None,
    )?;
    if String::from_utf8_lossy(&shallow_raw).trim() == "true" {
        ctx.git(
            &[
                "fetch",
                "--no-tags",
                "--unshallow",
                "--quiet",
                &ctx.remote,
                &default_ref,
            ],
            None,
            true,
            None,
            None,
        )?;
    } else {
        ctx.git(
            &["fetch", "--no-tags", "--quiet", &ctx.remote, &default_ref],
            None,
            true,
            None,
            None,
        )?;
    }
    let tip_raw = ctx.git(
        &["rev-parse", "--verify", "FETCH_HEAD"],
        None,
        false,
        None,
        None,
    )?;
    let tip_sha = std::str::from_utf8(&tip_raw)
        .map_err(|_| CiError::new("non-UTF-8 FETCH_HEAD SHA"))?
        .trim()
        .to_owned();
    if !is_ancestor(ctx, head_sha, &tip_sha)? {
        return Err(CiError::new(format!(
            "the checkout {head_sha} is not on {default_branch}"
        )));
    }
    check_snapshot_stability(ctx, head_sha, &tip_sha)?;
    Ok(tip_sha)
}

fn propose_one(
    ctx: &ProposeContext,
    candidate: &CandidateFile<'_>,
    head_sha: &str,
    tip_sha: &str,
    default_branch: &str,
    bot: &BotIdentity,
) -> Result<FormulaOutcome, CiError> {
    let name = &candidate.formula.name;
    let verified_ref = FormulaBranch::parse_ref(FormulaBranch::for_formula(name).as_ref_name())?;
    ctx.git(
        &["check-ref-format", verified_ref.as_ref_name()],
        None,
        false,
        None,
        None,
    )?;
    let plan = match plan_branch_and_pull(
        ctx,
        candidate,
        &verified_ref,
        head_sha,
        tip_sha,
        default_branch,
        bot,
    )? {
        PullPlan::Unchanged => return Ok(FormulaOutcome::Unchanged),
        PullPlan::Skipped(existing) => {
            return Ok(FormulaOutcome::Skipped {
                tag: candidate.identity.tag.clone(),
                existing,
            });
        }
        PullPlan::Propose(plan) => plan,
    };
    let headline = bot.commit_subject(name, &candidate.identity.version);
    let body_text = pr_body(&candidate.formula.source, &candidate.identity.tag);
    let trailer = bot.trailer();
    if plan.need_push
        && let Some(ref pull) = plan.existing_pr
    {
        let gql = query_graphql_pull(ctx, pull.number)?;
        if gql.auto_merge_request.is_some() && !gql.matches_request(&headline, &trailer) {
            disable_auto_merge(ctx, &gql.id)?;
        }
    }
    let target_sha = if plan.need_push {
        push_proposal_branch(
            ctx,
            candidate,
            &verified_ref,
            &plan.expected_lease,
            tip_sha,
            bot,
        )?
    } else {
        plan.reusable_sha
            .ok_or_else(|| CiError::new("missing reusable proposal commit"))?
    };
    let (pr_number, pr_mutated) = reconcile_pull_metadata(
        ctx,
        plan.existing_pr,
        &verified_ref,
        default_branch,
        &target_sha,
        &headline,
        &body_text,
    )?;
    let mutated = reconcile_auto_merge(
        ctx,
        &verified_ref,
        pr_number,
        &headline,
        &trailer,
        &target_sha,
        plan.need_push || pr_mutated,
    )?;
    if mutated {
        let url = pr_url(&ctx.server, &ctx.tap, pr_number)?;
        Ok(FormulaOutcome::Proposed {
            version: candidate.identity.version.clone(),
            url,
            head_sha: target_sha,
        })
    } else {
        Ok(FormulaOutcome::Unchanged)
    }
}

pub(super) fn run_propose(args: &ProposeArgs) -> Result<String, CiError> {
    let ctx = ProposeContext::from_env()?;
    emit_masks_if_actions(&ctx)?;
    let head_raw = ctx.git(&["rev-parse", "--verify", "HEAD"], None, false, None, None)?;
    let head_sha = std::str::from_utf8(&head_raw)
        .map_err(|_| CiError::new("non-UTF-8 HEAD SHA"))?
        .trim()
        .to_owned();
    let config = read_tracked_config(&ctx, &head_sha)?;
    let candidate_dir = match &args.candidate_dir {
        Some(path) => path.clone(),
        None => super::candidate::default_candidate_dir()?,
    };
    let entries = read_candidate_directory(&candidate_dir, &ctx.checkout)?;
    let candidates = validate_candidate_entries(entries, &config)?;
    let bot = fetch_bot_identity(&ctx, config.bot_app.as_str())?;
    let default_branch = fetch_default_branch(&ctx)?;
    let tip_sha = fetch_tap_tip(&ctx, &head_sha, &default_branch)?;

    let mut report = String::new();
    let mut failures = Vec::new();
    for candidate in &candidates {
        match propose_one(&ctx, candidate, &head_sha, &tip_sha, &default_branch, &bot) {
            Ok(FormulaOutcome::Proposed {
                version,
                url,
                head_sha,
            }) => {
                let _ = writeln!(
                    report,
                    "{}: proposed {version} in {url} at {head_sha}",
                    candidate.formula.name
                );
            }
            Ok(FormulaOutcome::Unchanged) => {
                let _ = writeln!(report, "{}: unchanged", candidate.formula.name);
            }
            Ok(FormulaOutcome::Skipped { tag, existing }) => {
                let _ = writeln!(
                    report,
                    "skip {} {tag}: the tap already serves {existing}",
                    candidate.formula.name
                );
            }
            Err(error) => {
                failures.push(format!("{}: {error}", candidate.formula.name));
            }
        }
    }
    if !report.is_empty() {
        std::io::stdout()
            .write_all(report.as_bytes())
            .map_err(|error| CiError::new(format!("cannot write report: {error}")))?;
    }
    if failures.is_empty() {
        Ok(String::new())
    } else {
        Err(CiError::new(failures.join("\n")))
    }
}
