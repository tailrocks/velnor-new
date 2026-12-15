// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::steps_helpers::rustup_add;
use super::{CACHE_RESTORE, CACHE_SAVE, CargoLane, RenderedStep, Step, StepKind, Tests};
use crate::artifact_steps::{download_step, upload_cargo_log, upload_step};
use crate::base_steps::{
    cache_budget, cache_trim, sources_fetch, sources_fetch_all, sources_locks,
};
use crate::budget_steps::budget_step;
use crate::cache::cache_step;
use crate::cargo::{cargo_step, reports_tests};
use crate::checkout_step::checkout_step;
use crate::gate::verdict_step;
use crate::helper_steps::{
    audit_root_step, inputs_step, restore_inputs_step, restored_targets_step,
};
use crate::install_steps::{
    generator_check_step, install_generator_step, install_mise, install_step_helper, install_tools,
};

use crate::rules::Trust;
use crate::tools_steps::{tools_local_step, tools_lookup};
use velnor_model::{Job, WorkflowPlan};

const A_NEED_FAILED: &str =
    "${{ contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled') }}";

fn runs_repository_commands(kind: &StepKind) -> bool {
    matches!(
        kind,
        StepKind::Cargo(_)
            | StepKind::Lint(_)
            | StepKind::TestSetup { .. }
            | StepKind::Ansible { .. }
            | StepKind::GeneratorCheck { .. }
            | StepKind::Reuse(_)
    )
}

pub(super) fn step_body(
    step: &Step,
    audit: bool,
    tests: &Tests,
    lane: CargoLane,
    mise: &str,
    context: (&Job, &WorkflowPlan),
    (tools_save_timeout, target_dir_hoisted): (bool, bool),
) -> RenderedStep {
    let body = dispatch_body(
        step,
        audit,
        tests,
        lane,
        mise,
        context,
        (tools_save_timeout, target_dir_hoisted),
    );
    if runs_repository_commands(&step.kind) {
        return RenderedStep {
            trust: Trust::Configured,
            ..body
        };
    }
    body
}

fn dispatch_body(
    step: &Step,
    audit: bool,
    tests: &Tests,
    lane: CargoLane,
    mise: &str,
    context: (&Job, &WorkflowPlan),
    (tools_save_timeout, target_dir_hoisted): (bool, bool),
) -> RenderedStep {
    let kind = &step.kind;
    match kind {
        StepKind::ReportCaches { .. } => crate::report::lane(kind, tests.first_id()),
        StepKind::UploadMetrics => crate::report::artifact(true),
        StepKind::DownloadMetrics(verdict) => crate::report::download(verdict),
        StepKind::CheckMetrics {
            needs_max_bytes,
            trusted_api,
            verdict,
        } => crate::report::check(*needs_max_bytes, *trusted_api, verdict),
        StepKind::Checkout { depth, sparse } => checkout_step(*depth, sparse.as_deref()),
        StepKind::InstallTools { only } => install_tools(only.as_deref()),
        StepKind::InstallMise => install_mise(),
        StepKind::InstallMiseIsolated => crate::install_steps::install_mise_isolated(),
        StepKind::Lint(command) => crate::lint_steps::lint_step(command),
        StepKind::UploadArchive { name, file } => upload_step(name, file),
        StepKind::UploadGroupArtifact(upload) => crate::artifact_steps::group_artifact(upload),
        StepKind::InputsReadsExport { root, output } => {
            crate::inputs_reads_steps::export(root.as_ref(), output)
        }
        StepKind::UploadInputsReads { name, file } => {
            crate::artifact_steps::upload_lint_reads(name, file)
        }
        StepKind::DownloadInputsReads { lint_job, file, .. } => {
            crate::artifact_steps::download_lint_reads(lint_job, file)
        }
        StepKind::DownloadArchive { name, into } => download_step(name, into.as_ref()),
        StepKind::CacheRestore(key) => cache_step(CACHE_RESTORE, "Restore", key, true, mise),
        StepKind::CacheLookup(key) => tools_lookup(key, mise),
        StepKind::CacheSave(key) => cache_step(CACHE_SAVE, "Save", key, false, mise),
        StepKind::CacheDecide { .. }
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
        | StepKind::AdvisoryFetch { .. }
        | StepKind::ToolsLocal(_, _)
        | StepKind::TestSetup { .. }
        | StepKind::Ansible { .. }
        | StepKind::GeneratorCheck { .. }
        | StepKind::InstallGenerator(_)
        | StepKind::InstallHelper(_)
        | StepKind::SayDraftFailed
        | StepKind::FailOnDraftRun
        | StepKind::ClearRunLabel
        | StepKind::CarryRequiredVerdict(_)
        | StepKind::UploadCargoLog
        | StepKind::Verdict { .. }
        | StepKind::FailWhenANeedFailed
        | StepKind::Budget { .. } => step_body_rest(
            step,
            audit,
            tests,
            lane,
            mise,
            context,
            (tools_save_timeout, target_dir_hoisted),
        ),
    }
}

fn step_body_rest(
    step: &Step,
    audit: bool,
    tests: &Tests,
    lane: CargoLane,
    mise: &str,
    context: (&Job, &WorkflowPlan),
    (tools_save_timeout, target_dir_hoisted): (bool, bool),
) -> RenderedStep {
    let (job, plan) = context;
    let kind = &step.kind;
    match kind {
        StepKind::CacheDecide { .. } | StepKind::PublicSources { .. } => {
            crate::base_steps::public::render(kind)
        }
        StepKind::SourcesLocks(locks) => sources_locks(locks),
        StepKind::CacheResult(lanes) => crate::cache_upload::result(lanes),
        StepKind::CacheVerify { lane, family } => crate::cache_upload::verify(lane, *family),
        StepKind::CacheTrim { lane, family } => cache_trim(lane, *family),
        StepKind::CacheBudget(bytes) => cache_budget(*bytes),
        StepKind::CachePurgePrivate => crate::base_steps::cache_purge_private(),
        StepKind::CacheSweep(scope) => crate::base_steps::cache_sweep(*scope),
        StepKind::DeltaPrepare(root) => crate::delta_steps::delta_step(root, "prepare"),
        StepKind::DeltaApply(root) => crate::delta_steps::delta_step(root, "apply"),
        StepKind::DeltaStage(root, packages) => crate::delta_steps::delta_stage(root, packages),
        StepKind::RustComponents(components) => rustup_add("component", components),
        StepKind::RustTargets(targets) => rustup_add("target", targets),
        StepKind::SourcesFetch { position, .. } => sources_fetch(*position, lane),
        StepKind::SourcesFetchAll { manifests, .. } => sources_fetch_all(manifests, lane),
        StepKind::Cargo(command) => cargo_step(
            command,
            step.manifest.as_ref(),
            &step.features,
            audit,
            lane,
            reports_tests(command).then(|| tests.id(step.reads.as_ref().map(|plan| &plan.slug))),
        ),
        StepKind::Helper(_)
        | StepKind::Prepare(_)
        | StepKind::ToolsComponents
        | StepKind::InputsAuditRoot(_)
        | StepKind::InputsAuditRootWithLintReads { .. }
        | StepKind::MergeGroupPassed { .. }
        | StepKind::MergeQueueCheck
        | StepKind::Reuse(_)
        | StepKind::TestGroupsCheck(_)
        | StepKind::InputsSave { .. }
        | StepKind::InputsRestore { .. }
        | StepKind::RestoredTargets { .. } => step_body_helper_steps(step, target_dir_hoisted),
        StepKind::MbxRemote { from_pin } => mbx_remote_for(*from_pin, job, plan),
        StepKind::MbxPin => crate::helper_steps::mbx_pin_step(),
        StepKind::CratesMirror(mirror) => crate::helper_steps::mirror_step(mirror),
        StepKind::MbxStore | StepKind::MbxPrivate => crate::helper_steps::mbx_local_step(kind),
        StepKind::MbxOutDirs => crate::mbx_out_dirs::mbx_out_dirs_step(),
        StepKind::MbxGrant => crate::mbx_grant::mbx_grant_step(),
        StepKind::MbxRedeem => crate::mbx_grant::mbx_redeem_step(),
        StepKind::RepositoryPrivacy
        | StepKind::PrivateCheck
        | StepKind::PrivateToken { .. }
        | StepKind::PrivateFetch { .. }
        | StepKind::Handoff(_)
        | StepKind::ReleaseAssets { .. } => crate::private_steps::render(kind),
        StepKind::AdvisoryFetch { configs } => crate::private_steps::advisory_fetch(configs),
        StepKind::ToolsLocal(_, _)
        | StepKind::TestSetup { .. }
        | StepKind::Ansible { .. }
        | StepKind::GeneratorCheck { .. }
        | StepKind::InstallGenerator(_)
        | StepKind::InstallHelper(_)
        | StepKind::SayDraftFailed
        | StepKind::FailOnDraftRun
        | StepKind::ClearRunLabel
        | StepKind::CarryRequiredVerdict(_)
        | StepKind::UploadCargoLog
        | StepKind::Verdict { .. }
        | StepKind::FailWhenANeedFailed
        | StepKind::Budget { .. } => step_body_tail(step, lane, mise, tools_save_timeout),
        StepKind::ReportCaches { .. }
        | StepKind::UploadMetrics
        | StepKind::DownloadMetrics(_)
        | StepKind::CheckMetrics { .. }
        | StepKind::Checkout { .. }
        | StepKind::InstallTools { .. }
        | StepKind::InstallMise
        | StepKind::InstallMiseIsolated
        | StepKind::Lint(_)
        | StepKind::UploadArchive { .. }
        | StepKind::UploadGroupArtifact(_)
        | StepKind::DownloadArchive { .. }
        | StepKind::CacheRestore(_)
        | StepKind::CacheLookup(_)
        | StepKind::InputsReadsExport { .. }
        | StepKind::UploadInputsReads { .. }
        | StepKind::DownloadInputsReads { .. }
        | StepKind::CacheSave(_) => unreachable!(),
    }
}

fn step_body_helper_steps(step: &Step, target_dir_hoisted: bool) -> RenderedStep {
    let directory = step.directory.as_ref();
    match &step.kind {
        StepKind::Helper(command) => crate::helper_steps::helper_step(*command),
        StepKind::Prepare(locks) => crate::helper_steps::prepare_step(locks),
        StepKind::ToolsComponents => crate::helper_steps::components_step(),
        StepKind::InputsAuditRoot(directory) => audit_root_step(directory.as_ref()),
        StepKind::InputsAuditRootWithLintReads { directory, file } => {
            crate::inputs_reads_steps::audit(directory.as_ref(), file)
        }
        StepKind::MergeGroupPassed { required } => crate::helper_steps::merge_group_step(required),
        StepKind::MergeQueueCheck => crate::helper_steps::merge_queue_step(),
        StepKind::Reuse(step) => crate::verdict_steps::reuse_step(step),
        StepKind::TestGroupsCheck(g) => crate::helper_steps::test_groups_step(g, &step.features),
        StepKind::InputsSave { target, cli } => inputs_step("save", target, directory, *cli),
        StepKind::InputsRestore { roots, cli } => restore_inputs_step(roots, directory, *cli),
        StepKind::RestoredTargets {
            targets,
            expiry,
            own_target,
            cli,
        } => restored_targets_step(
            targets,
            own_target.as_ref(),
            *expiry,
            target_dir_hoisted,
            *cli,
        ),
        _ => unreachable!(),
    }
}

fn step_body_tail(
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

fn mbx_remote_for(from_pin: bool, job: &Job, plan: &WorkflowPlan) -> RenderedStep {
    crate::helper_steps::mbx_remote_step(
        from_pin,
        crate::job_helper::at_least(job, plan, crate::helper_steps::MBX_REMOTE_ACTION_HELPER),
    )
}

fn fail_when_a_need_failed() -> RenderedStep {
    RenderedStep {
        name: "Fail when a Rust job failed or was cancelled".to_owned(),
        condition: Some(A_NEED_FAILED.to_owned()),
        run: Some("exit 1".to_owned()),
        ..RenderedStep::generated()
    }
}
