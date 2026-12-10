// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{HelperCommand, Job, MbxRemote, MbxStats, MbxStore, RepoFacts, Step, StepKind};

use crate::mbx_pin::{MBX_PIN_HELPER, MBX_TOOL, exact_release};
use crate::plan::{MBX_STORE_OUT_DIR_HELPER, step};

// helper-gate: first in tools-v0.1.111 via 534aa8684b
pub(crate) const MBX_OUT_DIR_HELPER: (u64, u64, u64) = (0, 1, 111);
// helper-gate: first in tools-v0.1.112 via 4ed1cf44b7
pub(crate) const MBX_COMPILING_ONLY_HELPER: (u64, u64, u64) = (0, 1, 112);
// helper-gate: first in tools-v0.1.111 via 351e1f2a59
const MBX_REPORTS_HELPER: (u64, u64, u64) = (0, 1, 111);
const MBX_BUNDLE_HELPER: (u64, u64, u64) = (0, 1, 129);
const MBX_REPORTS_RELEASE: (u64, u64, u64) = (1, 30, 0);
// helper-gate: first in tools-v0.1.132 via aa9f31cfaacc21d4a3831fb9754b6eef0df460e5
const MBX_REMOTE_PRIVATE_STORE_HELPER: (u64, u64, u64) = (0, 1, 132);

pub(crate) fn apply(facts: &RepoFacts, jobs: &mut [Job]) {
    let remote = facts.config.mbx_remote == MbxRemote::GithubActions;
    let from_pin = facts
        .helper
        .as_ref()
        .is_some_and(|helper| helper.version().at_least(MBX_PIN_HELPER));
    let shared = facts.config.mbx_store == MbxStore::Shared;
    let remote_private_store = facts
        .helper
        .as_ref()
        .is_some_and(|helper| helper.version().at_least(MBX_REMOTE_PRIVATE_STORE_HELPER));
    let bundles = shared
        && facts
            .helper
            .as_ref()
            .is_some_and(|helper| helper.version().at_least(MBX_BUNDLE_HELPER));
    let isolated = facts.config.mbx.routed() && (shared || !remote || remote_private_store);
    let out_dirs_in_target = facts
        .helper
        .as_ref()
        .is_some_and(|helper| helper.version().at_least(MBX_OUT_DIR_HELPER));
    let private_store_writes_out_dirs = out_dirs_in_target && isolated && !shared;
    let compiling_only = facts
        .helper
        .as_ref()
        .is_some_and(|helper| helper.version().at_least(MBX_COMPILING_ONLY_HELPER));
    let stats = if facts.config.mbx.routed()
        && facts
            .helper
            .as_ref()
            .is_some_and(|helper| helper.version().at_least(MBX_REPORTS_HELPER))
        && !pinned_before_reports(facts)
    {
        MbxStats::Reports
    } else {
        MbxStats::Summary
    };
    for job in jobs {
        if !compiles(job) {
            if compiling_only && !prepares_cargo(job) {
                job.steps.retain(|step| !is_shared_store_step(&step.kind));
            }
            let holds_store = job
                .steps
                .iter()
                .any(|step| is_shared_store_step(&step.kind));
            if (compiling_only && facts.config.mbx.routed()) || (isolated && holds_store) {
                insert(job, &[StepKind::MbxPrivate], After::Helper);
            }
            continue;
        }
        job.mbx_stats = stats;
        if remote && facts.private_sources.is_none() {
            let remote_steps = if from_pin {
                vec![StepKind::MbxPin, StepKind::MbxRemote { from_pin }]
            } else {
                vec![StepKind::MbxRemote { from_pin }]
            };
            let store_writes = job.steps.iter().any(|step| step.kind == StepKind::MbxStore)
                && facts
                    .helper
                    .as_ref()
                    .is_some_and(|helper| helper.version().at_least(MBX_STORE_OUT_DIR_HELPER));
            let remote_writes_out_dirs =
                out_dirs_in_target && !private_store_writes_out_dirs && !store_writes;
            insert(
                job,
                &with_out_dirs(remote_steps, remote_writes_out_dirs),
                After::Tools,
            );
        }
        if isolated {
            insert(
                job,
                &with_out_dirs(vec![StepKind::MbxPrivate], private_store_writes_out_dirs),
                After::Helper,
            );
        }
        if bundles
            && job
                .steps
                .iter()
                .any(|step| is_shared_store_step(&step.kind))
        {
            insert(
                job,
                &[StepKind::Helper(HelperCommand::MbxBundleStart)],
                After::Tools,
            );
            insert(
                job,
                &[StepKind::Helper(HelperCommand::MbxBundleFinish)],
                After::End,
            );
        }
    }
}

fn with_out_dirs(mut kinds: Vec<StepKind>, in_target: bool) -> Vec<StepKind> {
    if in_target {
        kinds.push(StepKind::MbxOutDirs);
    }
    kinds
}

fn pinned_before_reports(facts: &RepoFacts) -> bool {
    facts.tools.tools.get(MBX_TOOL).is_some_and(|pin| {
        pin.requested.iter().any(|request| {
            exact_release(&request.version).is_some_and(|text| {
                let mut parts = text.split('.').filter_map(|part| part.parse::<u64>().ok());
                let release = (
                    parts.next().unwrap_or(0),
                    parts.next().unwrap_or(0),
                    parts.next().unwrap_or(0),
                );
                release < MBX_REPORTS_RELEASE
            })
        })
    })
}

#[derive(Clone, Copy)]
enum After {
    Tools,
    Helper,
    End,
}

fn is_shared_store_step(kind: &StepKind) -> bool {
    matches!(kind, StepKind::MbxStore)
}

fn prepares_cargo(job: &Job) -> bool {
    job.steps
        .iter()
        .any(|step| matches!(step.kind, StepKind::Prepare(_)))
}

fn compiles(job: &Job) -> bool {
    job.steps.iter().any(|step| match &step.kind {
        StepKind::Cargo(command) => command.builds(),
        StepKind::GeneratorCheck { from_source } => *from_source,
        _ => false,
    })
}

fn insert(job: &mut Job, kinds: &[StepKind], place: After) {
    let Some(at) = job
        .steps
        .iter()
        .position(|step| matches!(step.kind, StepKind::InstallTools { .. }))
    else {
        return;
    };
    let installed = job.steps[at].clone();
    let steps: Vec<Step> = kinds
        .iter()
        .map(|kind| Step {
            gate: installed.gate.clone(),
            pr: installed.pr,
            ..step(kind.clone())
        })
        .collect();
    let index = match place {
        After::Tools => at + 1,
        After::End => job.steps.len(),
        After::Helper => job
            .steps
            .iter()
            .rposition(|step| {
                matches!(
                    step.kind,
                    StepKind::InstallHelper(_) | StepKind::Helper(HelperCommand::Plan)
                )
            })
            .map_or(at, |helper| (helper + 1).min(at)),
    };
    job.steps.splice(index..index, steps);
}
