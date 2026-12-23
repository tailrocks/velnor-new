// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::HelperRelease;
use velnor_model::helper_gates::{SOURCES_HOLD_HELPER, SOURCES_QUEUE_HELPER};

use super::producer::Candidate;
use super::recipients::{self, KEY_WAIT_MINUTES};
use super::{RECIPIENTS, api_env};
use crate::rules::{RenderedStep, Value};

const QUEUE_WAIT_MINUTES: u16 = 120;
const FETCH_AND_UPLOAD_MINUTES: u16 = 10;
const END_MARGIN_MINUTES: u16 = 5;
const JOB_LIMIT_MINUTES: u16 = 360;
const SLIM_LABEL: &str = "ubuntu-slim";
const SLIM_LIMIT_MINUTES: u16 = 15;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reruns {
    FailedJobs,
    AllJobsOnly,
}

#[derive(Clone, Copy)]
pub(crate) struct Hold {
    minutes: u16,
    until_job_minute: u16,
}

fn longest<'a>(candidates: impl Iterator<Item = &'a Candidate>) -> Option<u16> {
    candidates.map(|candidate| candidate.timeout_minutes).max()
}

fn seal_minutes(candidates: &[Candidate], helper: Option<&HelperRelease>) -> u16 {
    let queue = if helper.is_some_and(|helper| helper.version().at_least(SOURCES_QUEUE_HELPER)) {
        QUEUE_WAIT_MINUTES
    } else {
        0
    };
    longest(candidates.iter()).map_or(0, |longest| {
        longest.max(queue).saturating_add(KEY_WAIT_MINUTES)
    })
}

fn job_limit(runner: &str) -> u16 {
    if runner.eq_ignore_ascii_case(SLIM_LABEL) {
        SLIM_LIMIT_MINUTES
    } else {
        JOB_LIMIT_MINUTES
    }
}

impl Hold {
    pub(crate) fn of(
        candidates: &[Candidate],
        runner: &str,
        helper: Option<&HelperRelease>,
        reruns: Reruns,
    ) -> Option<Self> {
        let supported = helper.is_some_and(|helper| helper.version().at_least(SOURCES_HOLD_HELPER));
        if !supported || reruns == Reruns::AllJobsOnly {
            return None;
        }
        let wanted = longest(candidates.iter().filter(|candidate| !candidate.optional))?;
        let seal = seal_minutes(candidates, helper).saturating_add(FETCH_AND_UPLOAD_MINUTES);
        let minutes = wanted.min(job_limit(runner).saturating_sub(seal));
        (minutes > 0).then(|| Self {
            minutes,
            until_job_minute: seal
                .saturating_add(minutes)
                .saturating_sub(END_MARGIN_MINUTES),
        })
    }

    pub(super) fn budget_argument(self) -> String {
        format!(" --hold-minutes {}", self.minutes)
    }

    pub(super) fn step(self, candidates: &[Candidate], asset_count: usize) -> RenderedStep {
        let required: Vec<Candidate> = candidates
            .iter()
            .filter(|candidate| !candidate.optional)
            .cloned()
            .collect();
        let mut env = api_env();
        env.extend([
            (
                "ACTIONS_RUNTIME_TOKEN".to_owned(),
                Value::Text(String::new()),
            ),
            (
                RECIPIENTS.to_owned(),
                recipients::value(&required, asset_count),
            ),
        ]);
        RenderedStep {
            name: "Fail when a job that got a copy fails, so that a re-run seals again".to_owned(),
            env,
            run: Some(format!(
                "velnor-ci sources hold --recipients-env {RECIPIENTS} --minutes {} --until-job-minute {}",
                self.minutes, self.until_job_minute
            )),
            ..RenderedStep::generated()
        }
    }
}

pub(crate) fn timeout_minutes(
    candidates: &[Candidate],
    helper: Option<&HelperRelease>,
    hold: Option<Hold>,
) -> u16 {
    seal_minutes(candidates, helper).saturating_add(hold.map_or(0, |hold| {
        hold.minutes.saturating_add(FETCH_AND_UPLOAD_MINUTES)
    }))
}
