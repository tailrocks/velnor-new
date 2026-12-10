// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_model::{
    CancelSupersededPush, DocsRun, JobAuthorityRouting, OnMain, PushAfterMergeGroup,
    ReusePrVerdict, RustCiConfig,
};

use crate::error::Reason;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawCi {
    skip_push_after_merge_group: Option<bool>,
    cancel_superseded_push: Option<bool>,
    reuse_pr_verdict: Option<bool>,
    route_by_job_authority: Option<bool>,
}

pub(crate) fn push_after_merge_group(ci: Option<&RawCi>) -> PushAfterMergeGroup {
    ci.and_then(|ci| ci.skip_push_after_merge_group)
        .unwrap_or(false)
        .into()
}

pub(crate) fn cancel_superseded_push(ci: Option<&RawCi>) -> CancelSupersededPush {
    ci.and_then(|ci| ci.cancel_superseded_push)
        .unwrap_or(false)
        .into()
}

pub(crate) fn check(config: &RustCiConfig) -> Result<(), Reason> {
    let queue_judges_everything = config.push_after_merge_group
        == PushAfterMergeGroup::SkipWhenQueueRunPassed
        && config.docs_run == DocsRun::Always
        && config.check_alone_run == DocsRun::Always;
    let covered = config.on_main == OnMain::Everything || queue_judges_everything;
    if config.cancel_superseded_push == CancelSupersededPush::On && !covered {
        return Err(Reason::CancelPushWithoutCoverage);
    }
    Ok(())
}

pub(crate) fn reuse_pr_verdict(ci: Option<&RawCi>) -> ReusePrVerdict {
    ci.and_then(|ci| ci.reuse_pr_verdict)
        .unwrap_or(false)
        .into()
}

pub(crate) fn job_authority_routing(ci: Option<&RawCi>) -> JobAuthorityRouting {
    ci.and_then(|ci| ci.route_by_job_authority)
        .unwrap_or(false)
        .into()
}
