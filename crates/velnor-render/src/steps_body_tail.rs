// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{CargoLane, RenderedStep, Step, StepKind};
use crate::artifact_steps::upload_cargo_log;
use crate::budget_steps::budget_step;
use crate::gate::verdict_step;
use crate::install_steps::{generator_check_step, install_generator_step, install_step_helper};
use crate::tools_steps::tools_local_step;

const A_NEED_FAILED: &str =
    "${{ contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled') }}";

pub(super) fn step_body_tail(
    step: &Step,
    lane: CargoLane,
    mise: &str,
    tools_save_timeout: bool,
) -> RenderedStep {
    let kind = &step.kind;
    let directory = step.directory.as_ref();
    match kind {
        StepKind::ToolsLocal(verb, anchor) => {
            tools_local_step(*verb, anchor, mise, tools_save_timeout)
        }
        StepKind::TestSetup { name, run, .. } | StepKind::Ansible { name, run } => RenderedStep {
            name: name.clone(),
            run: Some(run.clone()),
            ..RenderedStep::generated()
        },
        StepKind::GeneratorCheck { from_source } => {
            generator_check_step(*from_source, directory, lane)
        }
        StepKind::InstallGenerator(release) => install_generator_step(release),
        StepKind::InstallHelper(release) => install_step_helper(release, step.pr),
        StepKind::SayDraftFailed => crate::draft_steps::say_draft_failed(),
        StepKind::FailOnDraftRun => crate::draft_steps::fail_on_draft(),
        StepKind::ClearRunLabel => crate::draft_steps::clear_run_label(),
        StepKind::WakeImage => crate::image_after_ci::wake_step(),
        StepKind::RecordPullRequest { carried } => crate::carry_steps::record(*carried),
        StepKind::CarryRequiredVerdict(check) => crate::carry_steps::carry_required_verdict(check),
        StepKind::UploadCargoLog => upload_cargo_log(),
        StepKind::Verdict {
            spec,
            needs_max_bytes,
        } => verdict_step(spec, *needs_max_bytes),
        StepKind::FailWhenANeedFailed => fail_when_a_need_failed(),
        StepKind::Budget {
            last,
            selection,
            required_check,
        } => budget_step(*last, selection.as_ref(), required_check.as_deref()),
        StepKind::ReportCaches { .. }
        | StepKind::UploadMetrics
        | StepKind::DownloadMetrics(_)
        | StepKind::CheckMetrics { .. }
        | StepKind::Checkout { .. }
        | StepKind::InstallTools { .. }
        | StepKind::InstallMise
        | StepKind::InstallMiseIsolated
        | StepKind::Lint(_)
        | StepKind::Preflight(_)
        | StepKind::UploadArchive { .. }
        | StepKind::UploadGroupArtifact(_)
        | StepKind::DownloadArchive { .. }
        | StepKind::CacheRestore(_)
        | StepKind::CacheLookup(_)
        | StepKind::CacheSave(_)
        | StepKind::CacheDecide { .. }
        | StepKind::PublicSources { .. }
        | StepKind::SourcesLocks(_)
        | StepKind::CacheResult(_)
        | StepKind::CacheVerify { .. }
        | StepKind::CacheTrim { .. }
        | StepKind::CacheBudget(_)
        | StepKind::CachePurgePrivate
        | StepKind::CacheSweep(_)
        | StepKind::DeltaPrepare(_)
        | StepKind::DeltaApply(_)
        | StepKind::DeltaStage(_, _)
        | StepKind::RustComponents(_)
        | StepKind::RustTargets(_)
        | StepKind::SourcesFetch { .. }
        | StepKind::SourcesFetchAll { .. }
        | StepKind::Cargo(_)
        | StepKind::Helper(_)
        | StepKind::Prepare(_)
        | StepKind::ToolsComponents
        | StepKind::InputsAuditRoot(_)
        | StepKind::InputsAuditRootWithLintReads { .. }
        | StepKind::InputsReadsExport { .. }
        | StepKind::UploadInputsReads { .. }
        | StepKind::DownloadInputsReads { .. }
        | StepKind::MergeGroupPassed { .. }
        | StepKind::MergeQueueCheck
        | StepKind::Reuse(_)
        | StepKind::TestGroupsCheck(_)
        | StepKind::InputsSave { .. }
        | StepKind::InputsRestore { .. }
        | StepKind::RestoredTargets { .. }
        | StepKind::MbxRemote { .. }
        | StepKind::MbxPin
        | StepKind::CratesMirror(_)
        | StepKind::MbxStore
        | StepKind::MbxPrivate
        | StepKind::MbxGrant
        | StepKind::MbxRedeem
        | StepKind::MbxOutDirs
        | StepKind::RepositoryPrivacy
        | StepKind::PrivateCheck
        | StepKind::PrivateToken { .. }
        | StepKind::PrivateFetch { .. }
        | StepKind::Handoff(_)
        | StepKind::ReleaseAssets { .. }
        | StepKind::AdvisoryFetch { .. } => unreachable!(),
    }
}

fn fail_when_a_need_failed() -> RenderedStep {
    RenderedStep {
        name: "Fail when a Rust job failed or was cancelled".to_owned(),
        condition: Some(A_NEED_FAILED.to_owned()),
        run: Some("exit 1".to_owned()),
        ..RenderedStep::generated()
    }
}
