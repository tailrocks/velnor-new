// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    AnchorSource, CacheKey, Job, JobId, RepoFacts, Route, Step, StepKind, ToolsAnchor,
};

fn anchor_of(step: &mut Step) -> Option<&mut ToolsAnchor> {
    match &mut step.kind {
        StepKind::ToolsLocal(_, anchor)
        | StepKind::CacheRestore(CacheKey::Tools { anchor, .. })
        | StepKind::CacheSave(CacheKey::Tools { anchor, .. }) => Some(anchor),
        _ => None,
    }
}

pub fn read_own_anchors(facts: &RepoFacts, jobs: &mut [Job], route: impl Fn(&JobId) -> Route) {
    for job in jobs {
        let own = route(&job.id);
        let mut first = None;
        for (index, step) in job.steps.iter_mut().enumerate() {
            let Some(anchor) = anchor_of(step) else {
                continue;
            };
            let ToolsAnchor::Restored(AnchorSource::Job(source)) = anchor else {
                continue;
            };
            if route(source) == own {
                continue;
            }
            *anchor = ToolsAnchor::Restored(AnchorSource::ThisJob);
            first.get_or_insert(index);
        }
        if let Some(index) = first {
            let gate = job.steps[index].gate.clone();
            let reads = crate::plan_tools::tools_anchor_read(facts, &[])
                .into_iter()
                .map(|step| Step {
                    gate: gate.clone(),
                    ..step
                });
            job.steps.splice(index..index, reads);
        }
    }
}
