// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_model::{
    CacheKey, CargoCommand, GateNeed, HelperCommand, Job, RepoPath, SetupOrder, Step, StepKind,
    WorkflowPlan, group_output_name,
};

use crate::artifact_steps::{download_step, upload_cargo_log, upload_step};
use crate::base_steps::{
    cache_budget, cache_trim, lane_outputs, sources_fetch, sources_fetch_all, sources_locks,
    trimmed_lane,
};
use crate::budget_steps::budget_step;
use crate::cache::cache_step;
use crate::cargo::{CargoLane, cargo_step, reports_tests};
use crate::checkout_step::checkout_step;
use crate::gate::{
    PLAN_STEP, Setup, admission, condition, merge_group_skipped, output, plan_read, plan_source,
    sources_step, verdict_step,
};
use crate::helper_steps::{inputs_step, restore_inputs_step, restored_targets_step};
pub(crate) use crate::install_steps::install_helper;
use crate::install_steps::{
    generator_check_step, install_generator_step, install_mise, install_tools,
};
use crate::permission_pairs;
use crate::rules::{RenderedJob, RenderedStep, Value};
use crate::save_gate::SaveGate;
use crate::tests::Tests;

pub(crate) const PREPARE_STEP: &str = "prepare";
pub(crate) const RUN: &str = "velnor-ci run --";
pub(crate) const RUN_DOCTESTS: &str = "velnor-ci run --require-doctests=$DOCTESTS_KNOWN --";
pub(crate) const CHECKOUT: &str = "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1";
pub(crate) const MISE: &str = "jdx/mise-action@236a21c3b91f5db6d4e174b348674a0f0caac06d";
pub(crate) const UPLOAD_ARTIFACT: &str =
    "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9";
pub(crate) const DOWNLOAD_ARTIFACT: &str =
    "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333";

pub(crate) const ATTEST_BUILD_PROVENANCE: &str =
    "actions/attest-build-provenance@4d101475d8b20a2381f78447822ac1eab6504dd8";

pub(crate) const MISE_VERSION: &str = "2026.11.10";
#[path = "chained_save.rs"]
mod chained_save;
#[path = "steps_helpers.rs"]
mod steps_helpers;
#[path = "steps_outputs.rs"]
mod steps_outputs;
use steps_helpers::{
    after_setup, extra_conditions, leading_steps, report_env, root_key, rustup_add, trailing_steps,
    variable,
};
use steps_outputs::{merge_group_output, test_outputs};
pub(crate) const CACHE_RESTORE: &str =
    "actions/cache/restore@55cc8345863c7cc4c66a329aec7e433d2d1c52a9";
pub(crate) const CACHE_SAVE: &str = "actions/cache/save@55cc8345863c7cc4c66a329aec7e433d2d1c52a9";
const A_NEED_FAILED: &str =
    "${{ contains(needs.*.result, 'failure') || contains(needs.*.result, 'cancelled') }}";

pub(crate) fn rendered_job(job: &Job, plan: &WorkflowPlan) -> RenderedJob {
    let (restores, audit) = crate::base_steps::job_setup(job);
    let lane = crate::cargo::cargo_lane(job, plan);
    let tests = Tests::of(job);
    let mut steps =
        crate::helper_integrity::secure_steps(job, job_steps(job, restores, audit, &tests, lane));
    crate::verdict_steps::qualify_shared(&mut steps);
    let mut env = crate::cargo::hoist_target_dir(job, &mut steps);
    env.extend(crate::cargo_target::mbx_reports_env(job));
    env.extend(SaveGate::of(job).mode_env());
    crate::shared_runs::mark(job, &mut steps);
    crate::mise_digest::pin_to_runner_platform(
        RenderedJob {
            id: job.id.to_string(),
            name: job.name.clone(),
            check_name: crate::selection_name::title(job),
            comment: job.comment.clone(),
            env,
            needs: job.needs.iter().map(ToString::to_string).collect(),
            condition: Some(crate::verdict_steps::job_condition(
                crate::base_steps::audited_lane(
                    admission(
                        job.when,
                        job.gate.as_ref(),
                        job.pr,
                        &job.needs,
                        job.skip_after_merge_group.as_ref(),
                    ),
                    job,
                ),
                job,
            )),
            runs_on: job.runs_on.as_str().to_owned(),
            fork_runner: crate::workflow::fork_runner(job, plan),
            trusted_runner: crate::workflow::trusted_runner(job, plan),
            permissions: permission_pairs(&job.permissions),
            timeout_minutes: job.timeout_minutes,
            outputs: job
                .plan_outputs
                .iter()
                .map(|(slug, need)| {
                    let key = output(slug, *need);
                    let value = format!("${{{{ steps.{PLAN_STEP}.outputs.{key} }}}}");
                    (key, value)
                })
                .chain(job.group_outputs.iter().map(|(slug, name)| {
                    let key = group_output_name(slug, name);
                    let value = format!("${{{{ steps.{PLAN_STEP}.outputs.{key} }}}}");
                    (key, value)
                }))
                .chain(test_outputs(job, &tests))
                .chain(merge_group_output(job))
                .chain(crate::verdict_steps::outputs(job))
                .chain(crate::tools_steps::anchor_outputs(job))
                .chain(lane_outputs(&job.steps))
                .chain(crate::base_steps::public::job_output(&job.steps))
                .collect(),
            cache_mode: crate::cache::saving_mode(job),
            steps,
            ..RenderedJob::default()
        },
        crate::job_helper::release_of(job, plan),
    )
}

fn job_steps(
    job: &Job,
    restores: bool,
    audit: bool,
    tests: &Tests,
    lane: CargoLane,
) -> Vec<RenderedStep> {
    let gate = SaveGate::of(job);
    let verified = job
        .steps
        .iter()
        .any(|step| matches!(step.kind, StepKind::ToolsLocal(verb, _) if verb.checks_tools()));
    job.steps
        .iter()
        .enumerate()
        .scan(
            (false, BTreeMap::<Option<RepoPath>, Vec<String>>::new()),
            |(replanned, setups), (index, step)| {
                let setup = Setup::of(restores, *replanned);
                *replanned |= step.kind == StepKind::Helper(HelperCommand::PlanFull);
                let own = (step.setup_order == SetupOrder::AfterSetup
                    && matches!(step.kind, StepKind::TestSetup { .. }))
                .then(|| format!("test_setup_{index}"));
                let around = Around {
                    id: gate.id(index).or(own.as_deref()),
                    saved_after: gate.required(),
                    chained: job.chained_saves,
                    job_name: job.name.as_deref(),
                    privacy_gate: job
                        .steps
                        .iter()
                        .find(|step| step.kind == StepKind::RepositoryPrivacy)
                        .and_then(|step| step.gate.as_ref().or(job.gate.as_ref())),
                    after_setup: after_setup(step, setups),
                };
                let mut rendered = rendered_steps(step, setup, audit, tests, lane, &around);
                let tools_key = matches!(
                    &step.kind,
                    StepKind::CacheRestore(velnor_model::CacheKey::Tools { .. })
                        | StepKind::CacheSave(velnor_model::CacheKey::Tools { .. })
                );
                for body in &mut rendered {
                    body.shared |= verified && tools_key;
                }
                if let Some(id) = own {
                    setups.entry(root_key(step)).or_default().push(id);
                }
                let mut steps = Vec::from_iter(gate.saveable(index));
                steps.extend(crate::base_steps::audited_save(
                    job,
                    step,
                    rendered,
                    gate.audit_runs(index),
                ));
                Some(steps)
            },
        )
        .flatten()
        .collect()
}

/// What the job around a step adds to it.
struct Around<'a> {
    /// The id a compile or audit step gets so a save can wait for it.
    id: Option<&'a str>,
    saved_after: &'a [String],
    chained: bool,
    job_name: Option<&'a str>,
    privacy_gate: Option<&'a velnor_model::Gate>,
    after_setup: Vec<String>,
}

fn rendered_steps(
    step: &Step,
    setup: Setup,
    audit: bool,
    tests: &Tests,
    lane: CargoLane,
    around: &Around<'_>,
) -> Vec<RenderedStep> {
    let mut rendered = leading_steps(step, audit, lane);
    let mut body = step_body(step, audit, tests, lane);
    if body.id.is_none() {
        body.id = around.id.map(str::to_owned);
    }
    rendered.extend(crate::verdict_steps::with_twin(step, body));
    rendered.extend(trailing_steps(&step.kind, lane));
    for body in &mut rendered {
        if let (
            StepKind::Cargo(_) | StepKind::TestSetup { .. } | StepKind::GeneratorCheck { .. },
            Some(target),
        ) = (&step.kind, &step.target_dir)
        {
            body.env.push(crate::cargo::target_dir_env(target));
        }
        if lane.offline
            && matches!(
                step.kind,
                StepKind::TestSetup {
                    offline_after_private_fetch: true,
                    ..
                }
            )
        {
            body.env.push(crate::cargo::offline_env());
        }
        report_env(step, body, (around.job_name, around.privacy_gate), setup);
        let extra = crate::verdict_steps::for_body(
            extra_conditions(step, setup, &around.after_setup),
            body,
            setup == Setup::Replanned,
        );
        body.condition = chained_save::combined(
            around.chained,
            step,
            setup,
            &extra,
            around.saved_after,
            body.condition.take(),
        );
        body.env.extend(crate::private_steps::decide_env(step));
        body.working_directory = step.directory.as_ref().map(ToString::to_string);
        body.shared |= matches!(step.when, velnor_model::When::SaveVerifiedTools(_));
        if matches!(step.kind, StepKind::InputsSave { .. })
            && step.when != velnor_model::When::SaveBase
        {
            body.id = None;
        }
    }
    if let (Some(plan), StepKind::Cargo(command)) = (&step.reads, &step.kind) {
        let source = plan_source(&plan.from);
        let mains = 1 + usize::from(step.reuse.is_some());
        for main in rendered.iter_mut().rev().take(mains) {
            main.env.extend(command.plan_values().iter().map(|need| {
                let key = output(&plan.slug, *need);
                let read = plan_read(&source, &key, setup);
                (
                    variable(*need).to_owned(),
                    Value::Expr(format!("${{{{ {read} }}}}")),
                )
            }));
        }
    }
    if let Some(verify) = rendered
        .first()
        .and_then(|saved| crate::cache_upload::record(&step.kind, saved))
    {
        rendered.push(verify);
    }
    if let Some(note) = rendered.first().and_then(|saved| {
        crate::cache_upload::after_test_failure(&step.kind, saved, tests.failed(), |extra| {
            condition(
                velnor_model::When::NotCancelled,
                step.gate.as_ref(),
                setup,
                step.pr,
                extra,
                &[],
            )
        })
    }) {
        rendered.push(note);
    }
    rendered
}

fn step_body(step: &Step, audit: bool, tests: &Tests, lane: CargoLane) -> RenderedStep {
    let kind = &step.kind;
    let directory = step.directory.as_ref();
    match kind {
        StepKind::ReportCaches { .. } => crate::report::lane(kind, tests.first_id()),
        StepKind::UploadMetrics => crate::report::artifact(true),
        StepKind::DownloadMetrics => crate::report::artifact(false),
        StepKind::CheckMetrics {
            needs_max_bytes,
            trusted_api,
        } => crate::report::check(*needs_max_bytes, *trusted_api),
        StepKind::Checkout { depth, sparse } => checkout_step(*depth, sparse.as_deref()),
        StepKind::InstallTools { only } => install_tools(only.as_deref()),
        StepKind::InstallMise => install_mise(),
        StepKind::Lint(command) => crate::lint_steps::lint_step(command),
        StepKind::UploadArchive { name, file } => upload_step(name, file),
        StepKind::UploadGroupArtifact(upload) => crate::artifact_steps::group_artifact(upload),
        StepKind::DownloadArchive { name, into } => download_step(name, into.as_ref()),
        StepKind::CacheRestore(key) => cache_step(CACHE_RESTORE, "Restore", key, true),
        StepKind::CacheLookup(key) => crate::tools_steps::tools_lookup(key),
        StepKind::CacheSave(key) => cache_step(CACHE_SAVE, "Save", key, false),
        StepKind::CacheDecide { .. } | StepKind::PublicSources { .. } => {
            crate::base_steps::public::render(kind)
        }
        StepKind::SourcesLocks(locks) => sources_locks(locks),
        StepKind::CacheResult(lanes) => crate::cache_upload::result(lanes),
        StepKind::CacheVerify { lane, family } => crate::cache_upload::verify(lane, *family),
        StepKind::CacheTrim { lane, family } => cache_trim(lane, *family),
        StepKind::CacheBudget(bytes) => cache_budget(*bytes),
        StepKind::CachePurgePrivate => crate::base_steps::cache_purge_private(),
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
        StepKind::InputsClippy => cargo_step(
            &CargoCommand::Clippy { extra: vec![] },
            step.manifest.as_ref(),
            &step.features,
            true,
            lane,
            None,
        ),
        StepKind::Helper(command) => crate::helper_steps::helper_step(*command),
        StepKind::Prepare(locks) => crate::helper_steps::prepare_step(locks),
        StepKind::ToolsComponents => crate::helper_steps::components_step(),
        StepKind::InputsAuditRoot(directory) => {
            crate::helper_steps::audit_root_step(directory.as_ref())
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
            cli,
        } => restored_targets_step(targets, *expiry, *cli),
        StepKind::MbxRemote { from_pin } => crate::helper_steps::mbx_remote_step(*from_pin),
        StepKind::MbxPin => crate::helper_steps::mbx_pin_step(),
        StepKind::CratesMirror(mirror) => crate::helper_steps::mirror_step(mirror),
        StepKind::MbxStore | StepKind::MbxPrivate => crate::helper_steps::mbx_local_step(kind),
        StepKind::MbxOutDirs => crate::mbx_out_dirs::mbx_out_dirs_step(),
        StepKind::RepositoryPrivacy
        | StepKind::PrivateCheck { .. }
        | StepKind::PrivateToken { .. }
        | StepKind::PrivateFetch { .. }
        | StepKind::ReleaseAssets { .. } => crate::private_steps::render(kind),
        StepKind::AdvisoryFetch { configs } => crate::private_steps::advisory_fetch(configs),
        StepKind::ToolsLocal(verb, anchor) => crate::tools_steps::tools_local_step(*verb, anchor),
        StepKind::TestSetup { name, run, .. } | StepKind::Ansible { name, run } => RenderedStep {
            name: name.clone(),
            run: Some(run.clone()),
            ..RenderedStep::default()
        },
        StepKind::GeneratorCheck { from_source } => {
            generator_check_step(*from_source, directory, lane)
        }
        StepKind::InstallGenerator(release) => install_generator_step(release),
        StepKind::InstallHelper(release) => install_helper(release),
        StepKind::SayDraftFailed => crate::draft_steps::say_draft_failed(),
        StepKind::FailOnDraftRun => crate::draft_steps::fail_on_draft(),
        StepKind::ClearRunLabel => crate::draft_steps::clear_run_label(),
        StepKind::UploadCargoLog => upload_cargo_log(),
        StepKind::Verdict {
            spec,
            needs_max_bytes,
        } => verdict_step(spec, *needs_max_bytes),
        StepKind::FailWhenANeedFailed => RenderedStep {
            name: "Fail when a Rust job failed or was cancelled".to_owned(),
            condition: Some(A_NEED_FAILED.to_owned()),
            run: Some("exit 1".to_owned()),
            ..RenderedStep::default()
        },
        StepKind::Budget { last, selection } => budget_step(*last, selection.as_ref()),
    }
}
