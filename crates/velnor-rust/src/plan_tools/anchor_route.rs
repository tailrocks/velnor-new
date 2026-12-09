// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    AnchorSource, CacheKey, Gate, Job, JobId, PlanFrom, RepoFacts, Route, Step, StepKind,
    ToolsAnchor, ToolsLocalVerb, ToolsScope,
};

use super::{names_anchor_attempt, tools_anchored};
use crate::plan::step;

pub(crate) fn anchor_consumer_gates(jobs: &[Job], plan: &JobId) -> Vec<Gate> {
    let takes_anchor = |job: &Job| {
        job.steps.iter().any(|step| {
            matches!(
                &step.kind,
                StepKind::ToolsLocal(_, ToolsAnchor::Restored(AnchorSource::Job(from)), _) if from == plan
            )
        })
    };
    let mut gates = Vec::new();
    for job in jobs.iter().filter(|job| takes_anchor(job)) {
        let Some(gate) = &job.gate else {
            return Vec::new();
        };
        let gate = Gate {
            from: PlanFrom::ThisJob,
            ..gate.clone()
        };
        if !gates.contains(&gate) {
            gates.push(gate);
        }
    }
    gates
}

pub(crate) fn refresh_scoped_anchor_gates(jobs: &mut [Job], plan: &JobId) {
    let has_consumer = jobs.iter().any(|job| {
        job.steps.iter().any(|step| {
            matches!(
                &step.kind,
                StepKind::ToolsLocal(_, ToolsAnchor::Restored(AnchorSource::Job(from)), _) if from == plan
            )
        })
    });
    if !has_consumer {
        if let Some(job) = jobs.iter_mut().find(|job| &job.id == plan) {
            job.steps.retain(|step| {
                !matches!(
                    step.kind,
                    StepKind::ToolsLocal(
                        ToolsLocalVerb::AnchorFind
                            | ToolsLocalVerb::AnchorFindAttempt
                            | ToolsLocalVerb::AnchorRead,
                        _,
                        _
                    )
                )
            });
        }
        return;
    }
    let gates = anchor_consumer_gates(jobs, plan);
    if let Some(job) = jobs.iter_mut().find(|job| &job.id == plan) {
        for step in &mut job.steps {
            if matches!(
                step.kind,
                StepKind::ToolsLocal(
                    ToolsLocalVerb::AnchorFind
                        | ToolsLocalVerb::AnchorFindAttempt
                        | ToolsLocalVerb::AnchorRead,
                    _,
                    _
                )
            ) {
                step.any_gate.clone_from(&gates);
            }
        }
    }
}

pub(crate) fn tools_anchor_read(
    facts: &RepoFacts,
    any_gate: &[Gate],
    scope: Option<&ToolsScope>,
) -> Vec<Step> {
    if facts.tools.tools.is_empty() || !tools_anchored(facts) {
        return Vec::new();
    }
    let find = if names_anchor_attempt(facts) {
        ToolsLocalVerb::AnchorFindAttempt
    } else {
        ToolsLocalVerb::AnchorFind
    };
    [find, ToolsLocalVerb::AnchorRead]
        .map(|verb| Step {
            any_gate: any_gate.to_vec(),
            ..step(StepKind::ToolsLocal(
                verb,
                ToolsAnchor::Unanchored,
                scope.cloned(),
            ))
        })
        .into()
}

fn anchor_of(key: &mut CacheKey) -> Option<&mut ToolsAnchor> {
    match key {
        CacheKey::Tools { anchor, .. } | CacheKey::ScopedTools { anchor, .. } => Some(anchor),
        _ => None,
    }
}

fn anchors(kind: &mut StepKind) -> Vec<&mut ToolsAnchor> {
    match kind {
        StepKind::ToolsLocal(_, anchor, _) => vec![anchor],
        StepKind::CacheRestore(key) | StepKind::CacheLookup(key) | StepKind::CacheSave(key) => {
            anchor_of(key).into_iter().collect()
        }
        StepKind::ReportCaches {
            caches,
            saved,
            unsuppressed,
            ..
        } => caches
            .iter_mut()
            .chain(saved)
            .chain(unsuppressed)
            .filter_map(anchor_of)
            .collect(),
        _ => Vec::new(),
    }
}

pub fn read_own_anchors(facts: &RepoFacts, jobs: &mut [Job], route: impl Fn(&JobId) -> Route) {
    let scopes: std::collections::BTreeMap<JobId, Option<velnor_model::ToolsScope>> = jobs
        .iter()
        .map(|job| (job.id.clone(), crate::plan_tools_key::tools_scope(job)))
        .collect();
    for job in &mut *jobs {
        let own = route(&job.id);
        let own_scope = crate::plan_tools_key::tools_scope(job);
        let mut first = None;
        for (index, step) in job.steps.iter_mut().enumerate() {
            for anchor in anchors(&mut step.kind) {
                let ToolsAnchor::Restored(AnchorSource::Job(source)) = anchor else {
                    continue;
                };
                let same_scope = scopes.get(source).is_some_and(|scope| scope == &own_scope)
                    || (own_scope.is_none() && !scopes.contains_key(source));
                if route(source) == own && same_scope {
                    continue;
                }
                *anchor = ToolsAnchor::Restored(AnchorSource::ThisJob);
                first.get_or_insert(index);
            }
        }
        if let Some(index) = first {
            let gate = job.steps[index].gate.clone();
            let reads = tools_anchor_read(facts, &[], own_scope.as_ref())
                .into_iter()
                .map(|step| Step {
                    gate: gate.clone(),
                    ..step
                });
            job.steps.splice(index..index, reads);
        }
    }
    if scopes.values().any(Option::is_some) {
        crate::plan_tools::mark_anchor_keys(facts, jobs);
    }
}
