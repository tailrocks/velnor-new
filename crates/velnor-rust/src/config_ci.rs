// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_model::{
    CancelSupersededPush, JobAuthorityRouting, OnMain, PushAfterMergeGroup, ReleaseRunners,
    ReusePrVerdict, RustCiConfig,
};

use crate::config::{CONFIG_PATH, parse_fields};
use crate::error::{DetectError, Reason};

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

pub(crate) fn parse(bytes: &[u8], runners: ReleaseRunners) -> Result<RustCiConfig, DetectError> {
    let config = parse_fields(bytes, runners)?;
    check(&config).map_err(|reason| DetectError::invalid(&CONFIG_PATH, reason))?;
    Ok(config)
}

fn check(config: &RustCiConfig) -> Result<(), Reason> {
    if config.cancel_superseded_push == CancelSupersededPush::On
        && config.on_main != OnMain::Everything
    {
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
