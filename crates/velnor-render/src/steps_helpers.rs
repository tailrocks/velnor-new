// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::{
    CacheKey, CargoCommand, CargoLane, GateNeed, RenderedStep, Setup, Step, StepKind, Value,
    cargo_step, merge_group_skipped, sources_step, trimmed_lane,
};
use crate::plan_modes::plan_modes;
use velnor_model::helper_gates::MBX_REMOTE_ACTION_HELPER;
use velnor_model::{Job, RepoPath, SetupOrder, WorkflowPlan};

pub(super) fn saved_unless_hit(kind: &StepKind) -> Vec<String> {
    match kind {
        StepKind::CacheRestore(CacheKey::Delta { root, .. }) => vec![
            format!("steps.delta_base_{}.outcome == 'success'", root.slug()),
            format!(
                "steps.target_{}.outputs.cache-matched-key != ''",
                root.slug()
            ),
        ],
        StepKind::CacheSave(CacheKey::Sources { lane, .. }) => vec![format!(
            "steps.{}.outputs.cache-hit != 'true'",
            sources_step(lane.slug())
        )],
        StepKind::SourcesFetch { lane, position } => {
            let mut terms = vec![format!(
                "steps.{}.outputs.cache-hit != 'true'",
                sources_step(lane)
            )];
            if let Some(previous) = position.checked_sub(1) {
                terms.push(format!(
                    "steps.{}.outcome == 'success'",
                    crate::gate::sources_fetch_step(previous)
                ));
            }
            terms
        }
        StepKind::SourcesFetchAll { lane, .. } => vec![format!(
            "steps.{}.outputs.cache-hit != 'true'",
            sources_step(lane)
        )],
        StepKind::CacheTrim { lane, family } => vec![trimmed_lane(lane, *family)],
        StepKind::PrivateToken { cached, .. }
        | StepKind::PrivateFetch {
            cached,
            anonymous: false,
            ..
        } => crate::private_steps::unless_hit(cached),
        StepKind::Handoff(_) => {
            vec![crate::private_handoff::trusted_run()]
        }
        _ => Vec::new(),
    }
}

pub(super) fn trailing_steps(kind: &StepKind, lane: CargoLane) -> Vec<RenderedStep> {
    match kind {
        StepKind::SourcesFetchAll { manifests, .. } => {
            crate::base_steps::sources_fetch_all_rest(manifests, lane)
        }
        _ => Vec::new(),
    }
}

pub(super) fn variable(need: GateNeed) -> &'static str {
    match need {
        GateNeed::TestFilter => "TEST_FILTER",
        GateNeed::DoctestsKnown => "DOCTESTS_KNOWN",
        _ => "PACKAGE_ARGS",
    }
}

pub(super) fn rustup_add(kind: &str, items: &[String]) -> RenderedStep {
    RenderedStep {
        name: format!("Add Rust {kind}s"),
        run: Some(format!("rustup {kind} add {}", items.join(" "))),
        ..RenderedStep::generated()
    }
}

pub(super) fn needs_lint_reads_helper(step: &Step) -> bool {
    matches!(
        step.kind,
        StepKind::InputsReadsExport { .. }
            | StepKind::UploadInputsReads { .. }
            | StepKind::DownloadInputsReads { .. }
            | StepKind::InputsAuditRootWithLintReads { .. }
    )
}

pub(super) fn consuming(kind: &StepKind, rendered: Vec<RenderedStep>) -> Vec<RenderedStep> {
    if matches!(
        kind,
        StepKind::PrivateFetch {
            anonymous: false,
            ..
        }
    ) {
        return crate::private_steps::consume_fetch(rendered);
    }
    rendered
}

pub(super) fn mbx_remote_for(from_pin: bool, job: &Job, plan: &WorkflowPlan) -> RenderedStep {
    crate::helper_steps::mbx_remote_step(
        from_pin,
        crate::job_helper::at_least(job, plan, MBX_REMOTE_ACTION_HELPER),
    )
}

fn any_gate(step: &Step, setup: Setup) -> Option<String> {
    let gates: Vec<Vec<String>> = step
        .any_gate
        .iter()
        .map(|gate| crate::gate::gate_parts(gate, setup == Setup::Replanned))
        .collect();
    let first = gates.first()?;
    let shared: Vec<&String> = first
        .iter()
        .filter(|part| gates.iter().all(|parts| parts.contains(part)))
        .collect();
    let owns: Vec<Vec<&String>> = gates
        .iter()
        .map(|parts| parts.iter().filter(|part| !shared.contains(part)).collect())
        .collect();
    let mut terms: Vec<String> = shared.into_iter().cloned().collect();
    if owns.iter().any(Vec::is_empty) {
        return (!terms.is_empty()).then(|| terms.join(" && "));
    }
    let alternatives: Vec<String> = owns
        .iter()
        .map(|own| match own.as_slice() {
            [only] => (*only).clone(),
            _ => format!(
                "({})",
                own.iter()
                    .map(|part| part.as_str())
                    .collect::<Vec<_>>()
                    .join(" && ")
            ),
        })
        .collect();
    terms.push(format!("({})", alternatives.join(" || ")));
    Some(terms.join(" && "))
}

pub(super) fn extra_conditions(
    step: &Step,
    setup: Setup,
    (after, off_host): (&[String], Option<&str>),
) -> Vec<String> {
    let mut extra = saved_unless_hit(&step.kind);
    extra.extend(off_host.map(str::to_owned));
    extra.extend(crate::private_steps::repository_conditions(step));
    extra.extend(after.iter().map(String::as_str).map(setup_not_failed));
    extra.extend(
        step.hosted_only
            .then(|| crate::gate::NOT_SELF_HOSTED.to_owned()),
    );
    extra.extend(any_gate(step, setup));
    extra.extend(
        step.skip_when_cold
            .then(|| crate::gate::PREPARE_COLD.to_owned()),
    );
    extra.extend(
        step.skip_after_merge_group
            .as_ref()
            .map(|from| match &step.kind {
                StepKind::DownloadInputsReads { lint_job, .. }
                | StepKind::InputsAuditRootWithLintReads { lint_job, .. } => format!(
                    "({} || {} != '')",
                    merge_group_skipped(from, Setup::Restored),
                    crate::artifact_steps::lint_reads_id(lint_job),
                ),
                _ => merge_group_skipped(from, setup),
            }),
    );
    extra.extend(
        step.reuse
            .as_ref()
            .map(|reuse| crate::verdict_steps::skipped(reuse, setup == Setup::Replanned)),
    );
    extra
}

pub(super) fn leading_steps(step: &Step, audit: bool, lane: CargoLane) -> Vec<RenderedStep> {
    match &step.kind {
        StepKind::PrivateFetch {
            anonymous: true,
            rust_toolchain: Some(toolchain),
            ..
        } => vec![crate::private_steps::install_rust_toolchain(toolchain)],
        StepKind::Cargo(CargoCommand::Doctest) if audit => vec![cargo_step(
            &CargoCommand::BuildAll,
            step.manifest.as_ref(),
            &step.features,
            true,
            lane,
            None,
        )],
        StepKind::UploadGroupArtifact(upload) => {
            vec![crate::artifact_steps::group_stage(upload)]
        }
        _ => Vec::new(),
    }
}

pub(super) fn root_key(step: &Step) -> Option<RepoPath> {
    step.directory
        .clone()
        .or_else(|| step.manifest.as_ref().and_then(RepoPath::parent))
}

pub(super) fn after_setup(
    step: &Step,
    setups: &BTreeMap<Option<RepoPath>, Vec<String>>,
) -> Vec<String> {
    if step.setup_order != SetupOrder::AfterSetup {
        return Vec::new();
    }
    if matches!(step.kind, StepKind::TestSetup { .. }) {
        return setups.get(&root_key(step)).cloned().unwrap_or_default();
    }
    setups.values().flatten().cloned().collect()
}

pub(super) fn setup_not_failed(id: &str) -> String {
    format!("steps.{id}.outcome != 'failure' && steps.{id}.outcome != 'cancelled'")
}

pub(super) fn report_env(
    step: &Step,
    body: &mut RenderedStep,
    around: &super::Around<'_>,
    setup: Setup,
) {
    if !matches!(step.kind, StepKind::ReportCaches { .. }) {
        return;
    }
    if let Some(name) = around.job_name {
        body.env.push((
            "VELNOR_REPORT_JOB_NAME".to_owned(),
            Value::Text(name.to_owned()),
        ));
    }
    if let Some(machine) = around.machine {
        body.env.push((
            "VELNOR_REPORT_MACHINE".to_owned(),
            Value::Text(machine.as_str().to_owned()),
        ));
    }
    if let Some(gate) = around.privacy_gate {
        body.env.push((
            "VELNOR_REPORT_PLAN_MODE".to_owned(),
            Value::Expr(plan_modes(gate, setup)),
        ));
    }
}
