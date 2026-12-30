// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{HelperRelease, PrivateSources};

use super::KEY_STEP;
use super::hold::{Hold, Reruns, queue_wait_minutes, timeout_minutes};
use super::producer::{Candidate, Guards, Name, any_selected, steps, tokened};
use crate::rules::{RenderedJob, RenderedStep};

pub(crate) struct Derived<'a> {
    pub(crate) sources: &'a PrivateSources,
    pub(crate) head: Vec<RenderedStep>,
    pub(crate) restore: Option<String>,
    pub(crate) checked: bool,
    pub(crate) helper: &'a HelperRelease,
    pub(crate) reruns: Reruns,
}

fn bare(condition: &str) -> String {
    condition
        .trim_start_matches("${{ ")
        .trim_end_matches(" }}")
        .to_owned()
}

fn consumes(job: &RenderedJob) -> bool {
    job.steps
        .iter()
        .any(|step| step.id.as_deref() == Some(KEY_STEP))
}

fn candidate(job: &RenderedJob, cached: bool) -> Candidate {
    Candidate {
        key: job.id.clone(),
        name: Name::Plain(job.name.clone().unwrap_or_else(|| job.id.clone())),
        timeout_minutes: job.timeout_minutes,
        selected: job.condition.iter().map(|text| bare(text)).collect(),
        fetches: job
            .steps
            .iter()
            .filter(|step| {
                step.run
                    .as_deref()
                    .is_some_and(|run| run.starts_with("velnor-ci fetch --anonymous"))
            })
            .map(|step| RenderedStep {
                condition: None,
                ..tokened(step)
            })
            .collect(),
        cached,
        assets: false,
        optional: job.continue_on_error,
    }
}

pub(crate) fn insert(jobs: &mut Vec<RenderedJob>, derived: Derived<'_>) {
    let Some(first) = jobs.iter().position(consumes) else {
        return;
    };
    let Some(handoff) = derived.sources.handoff() else {
        return;
    };
    let candidates: Vec<Candidate> = jobs
        .iter()
        .filter(|job| consumes(job))
        .map(|job| candidate(job, derived.restore.is_some()))
        .collect();
    let mut needs: Vec<String> = Vec::new();
    for need in jobs
        .iter()
        .filter(|job| consumes(job))
        .flat_map(|job| job.needs.iter())
    {
        if !needs.contains(need) {
            needs.push(need.clone());
        }
    }
    let runner = derived.sources.producer_runner();
    let explicit_runner = derived.sources.runner.is_some();
    let queue = queue_wait_minutes(
        runner.as_str(),
        Some(derived.helper),
        derived.sources.hold,
        explicit_runner,
    );
    let hold = Hold::of(
        &candidates,
        runner.as_str(),
        Some(derived.helper),
        derived.reruns,
        derived.sources.hold,
        explicit_runner,
    );
    let mut all = derived.head;
    all.extend(steps(
        derived.sources,
        &[],
        &candidates,
        derived.restore.as_deref(),
        Guards {
            checked: derived.checked,
            hold,
            queue_wait_minutes: queue,
            ..Guards::default()
        },
    ));
    let producer = RenderedJob {
        id: velnor_model::PRIVATE_SOURCES_JOB.to_string(),
        needs,
        condition: any_selected(&candidates).map(|any| format!("${{{{ {any} }}}}")),
        environment: Some(handoff.environment.to_owned()),
        no_deployment: true,
        permissions: vec![
            ("actions".to_owned(), "read".to_owned()),
            ("contents".to_owned(), "read".to_owned()),
            ("pull-requests".to_owned(), "read".to_owned()),
        ],
        runs_on: runner.to_string(),
        timeout_minutes: timeout_minutes(&candidates, queue, hold),
        steps: all,
        ..RenderedJob::default()
    };
    jobs.insert(first, producer);
}

pub(crate) fn release(
    jobs: &mut Vec<RenderedJob>,
    sources: &PrivateSources,
    (verified, helper): (&str, &HelperRelease),
    reruns: Reruns,
) {
    insert(
        jobs,
        Derived {
            sources,
            head: vec![
                crate::release_steps::checkout(verified, 1),
                crate::steps::install_helper(helper),
            ],
            restore: None,
            checked: false,
            helper,
            reruns,
        },
    );
}
