// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{ADMITTED_EVENTS, Route, Routing, StepKind, TRUSTED_EVENT};

use crate::rules::RenderedJob;

const FROM_THIS_REPOSITORY: &str =
    "github.event.pull_request.head.repo.full_name == github.repository";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Fence {
    #[default]
    SameRepository,
    SameRepositoryRun,
    AdmittedEvents,
    HostedLegs,
}

pub(crate) fn admitted() -> String {
    let events: Vec<String> = ADMITTED_EVENTS
        .iter()
        .map(|event| match *event {
            "pull_request" => {
                format!("(github.event_name == 'pull_request' && {FROM_THIS_REPOSITORY})")
            }
            other => format!("github.event_name == '{other}'"),
        })
        .collect();
    format!("({})", events.join(" || "))
}

pub(crate) fn hosted_legs(job: &RenderedJob) -> String {
    let axis = job.runs_on_axis.as_deref().unwrap_or_default();
    let legs: Vec<String> = job
        .self_hosted_legs
        .iter()
        .map(|leg| format!("matrix.{axis} == '{}'", leg.replace('\'', "''")))
        .collect();
    format!("!({})", legs.join(" || "))
}

pub(crate) fn admitted_for(job: &RenderedJob) -> String {
    match job.runs_on_axis {
        Some(_) => format!("({} || {})", admitted(), hosted_legs(job)),
        None => admitted(),
    }
}

pub(crate) fn trusted_event(job: &RenderedJob) -> String {
    match job.fence {
        Fence::AdmittedEvents => format!("{} && {TRUSTED_EVENT}", admitted()),
        _ => TRUSTED_EVENT.to_owned(),
    }
}

pub(crate) fn routed(mut job: RenderedJob, route: Route) -> RenderedJob {
    match route {
        Route::Unchanged => {}
        Route::Fenced => job.fence = Fence::AdmittedEvents,
        Route::Hosted if job.runs_on_axis.is_some() && job.fork_runner.is_some() => {
            job.fence = Fence::HostedLegs;
            job.trusted_runner = None;
        }
        Route::Hosted => {
            if let Some(hosted) = job.fork_runner.take() {
                job.runs_on = hosted;
                job.trusted_runner = None;
            }
        }
    }
    job
}

pub(crate) fn off_host(routing: &Routing, kind: &StepKind) -> Option<String> {
    let (StepKind::CacheVerify { lane, .. } | StepKind::CacheTrim { lane, .. }) = kind else {
        return None;
    };
    (routing.route(lane.as_str()) == Route::Fenced).then(|| format!("!{}", admitted()))
}
