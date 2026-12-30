// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::helper_gates::{SOURCES_HOLD_HELPER, SOURCES_QUEUE_HELPER};
use velnor_model::{HelperRelease, names_known_github_runner};

use super::producer::Candidate;
use super::recipients::{self, KEY_WAIT_MINUTES};
use super::{RECIPIENTS, api_env};
use crate::rules::{RenderedStep, Value};

const QUEUE_WAIT_MINUTES: u16 = 120;
const FETCH_AND_UPLOAD_MINUTES: u16 = 10;
const END_MARGIN_MINUTES: u16 = 5;
const JOB_LIMIT_MINUTES: u16 = 360;
const SLIM_LABEL: &str = "ubuntu-slim";

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Reruns {
    FailedJobs,
    AllJobsOnly,
}

#[derive(Clone, Copy)]
pub(crate) struct Hold {
    longest: u16,
    minutes: u16,
    timeout: u16,
}

fn longest<'a>(candidates: impl Iterator<Item = &'a Candidate>) -> Option<u16> {
    candidates.map(|candidate| candidate.timeout_minutes).max()
}

pub(crate) fn queue_wait_minutes(
    runner: &str,
    helper: Option<&HelperRelease>,
    configured: Option<bool>,
    explicit_runner: bool,
) -> u16 {
    let supported = helper.is_some_and(|helper| helper.version().at_least(SOURCES_QUEUE_HELPER));
    let hosted = !explicit_runner && names_known_github_runner(runner);
    if supported && (hosted || configured == Some(true)) {
        QUEUE_WAIT_MINUTES
    } else {
        0
    }
}

pub(super) fn queue_argument(minutes: u16) -> String {
    if minutes == 0 {
        String::new()
    } else {
        format!(" --queue-wait-minutes {minutes}")
    }
}

fn seal_minutes(candidates: &[Candidate], queue: u16) -> u16 {
    longest(candidates.iter()).map_or(0, |longest| {
        longest.max(queue).saturating_add(KEY_WAIT_MINUTES)
    })
}

impl Hold {
    pub(crate) fn of(
        candidates: &[Candidate],
        runner: &str,
        helper: Option<&HelperRelease>,
        reruns: Reruns,
        configured: Option<bool>,
        explicit_runner: bool,
    ) -> Option<Self> {
        let supported = helper.is_some_and(|helper| helper.version().at_least(SOURCES_HOLD_HELPER));
        let slim = runner.eq_ignore_ascii_case(SLIM_LABEL);
        let enabled =
            configured.unwrap_or_else(|| !explicit_runner && names_known_github_runner(runner));
        if !supported || slim || reruns == Reruns::AllJobsOnly || !enabled {
            return None;
        }
        let longest = longest(candidates.iter().filter(|candidate| !candidate.optional))?;
        let queue = queue_wait_minutes(runner, helper, configured, explicit_runner);
        let seal = seal_minutes(candidates, queue).saturating_add(FETCH_AND_UPLOAD_MINUTES);
        let reserved = seal.saturating_add(END_MARGIN_MINUTES);
        let minutes = longest.min(JOB_LIMIT_MINUTES.saturating_sub(reserved));
        Some(Self {
            longest,
            minutes,
            timeout: reserved.saturating_add(minutes).min(JOB_LIMIT_MINUTES),
        })
    }

    pub(super) fn budget_argument(self) -> String {
        format!(" --hold-minutes {}", self.longest)
    }

    pub(super) fn step(
        self,
        candidates: &[Candidate],
        asset_count: usize,
        queue: u16,
    ) -> RenderedStep {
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
                "velnor-ci sources hold --recipients-env {RECIPIENTS} --minutes {} --until-job-minute {}{}",
                self.minutes,
                self.timeout.saturating_sub(END_MARGIN_MINUTES),
                queue_argument(queue)
            )),
            ..RenderedStep::generated()
        }
    }
}

pub(crate) fn timeout_minutes(candidates: &[Candidate], queue: u16, hold: Option<Hold>) -> u16 {
    seal_minutes(candidates, queue).max(hold.map_or(0, |hold| hold.timeout))
}
