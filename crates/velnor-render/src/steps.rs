// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use velnor_model::helper_gates::{INPUTS_LINT_READS_HELPER, TOOLS_SAVE_TIMEOUT_HELPER};

use velnor_model::{
    CacheKey, CargoCommand, GateNeed, HelperCommand, Job, MBX_GRANT_JOB, RepoPath, SetupOrder,
    Step, StepKind, WorkflowPlan, group_output_name,
};

use crate::base_steps::{lane_outputs, trimmed_lane};
use crate::cargo::{CargoLane, cargo_step};
use crate::gate::{
    PLAN_STEP, Setup, condition, merge_group_skipped, output, plan_read, plan_source, sources_step,
};
pub(crate) use crate::install_steps::install_helper;
use crate::permission_pairs;
use crate::rules::{RenderedJob, RenderedStep, Value};
use crate::save_gate::SaveGate;
use crate::tests::Tests;

pub(crate) const PREPARE_STEP: &str = "prepare";
pub(crate) const RUN: &str = "velnor-ci run --";
pub(crate) const RUN_DOCTESTS: &str = "velnor-ci run --require-doctests=$DOCTESTS_KNOWN --";
pub(crate) const CHECKOUT: &str = "actions/checkout@3d3c42e5aac5ba805825da76410c181273ba90b1";
pub(crate) const MISE: &str = "jdx/mise-action@409a78585f16b1cb5a75497118d8054c35839b01";
pub(crate) const UPLOAD_ARTIFACT: &str =
    "actions/upload-artifact@cf430e030ddbb5b0abf93d22962f4752f3646cd9";
pub(crate) const DOWNLOAD_ARTIFACT: &str =
    "actions/download-artifact@9000827ccba6bdab643e8b6fd33ac0654aef8333";

pub(crate) const ATTEST_BUILD_PROVENANCE: &str =
    "actions/attest-build-provenance@4d101475d8b20a2381f78447822ac1eab6504dd8";

#[path = "chained_save.rs"]
mod chained_save;
#[path = "steps_body.rs"]
mod steps_body;
#[path = "steps_helpers.rs"]
mod steps_helpers;
use steps_body::step_body;
#[path = "steps_outputs.rs"]
mod steps_outputs;
use steps_helpers::{
    after_setup, consuming, extra_conditions, leading_steps, needs_lint_reads_helper, report_env,
    root_key, trailing_steps, variable,
};
use steps_outputs::{merge_group_output, test_outputs};
pub(crate) const CACHE_RESTORE: &str =
    "actions/cache/restore@55cc8345863c7cc4c66a329aec7e433d2d1c52a9";
pub(crate) const CACHE_SAVE: &str = "actions/cache/save@55cc8345863c7cc4c66a329aec7e433d2d1c52a9";
fn rewrite_v30_runs(steps: &mut [RenderedStep], job: &Job, plan: &WorkflowPlan) {
    for step in steps {
        let Some(run) = step.run.as_deref() else {
            continue;
        };
        let capped = crate::mbx_v30::with_bun_caps(run, plan);
        let wrapped = crate::mbx_v30::with_mbx_exec(&capped, job);
        if wrapped != run {
            step.run = Some(wrapped);
        }
    }
}

pub(crate) fn rendered_job(
    job: &Job,
    plan: &WorkflowPlan,
    mise: Option<&velnor_model::MiseBinary>,
    budgets: &crate::private_handoff::ci::QueueBudgets,
) -> RenderedJob {
    let mise_version = mise.map_or(velnor_model::MISE_VERSION, |pin| pin.version);
    let (restores, audit) = crate::base_steps::job_setup(job);
    let lane = crate::cargo::cargo_lane(job, plan);
    let tests = Tests::of(job);
    let tools_save_timeout = crate::job_helper::at_least(job, plan, TOOLS_SAVE_TIMEOUT_HELPER);
    let raw = job_steps(
        job,
        plan,
        restores,
        audit,
        &tests,
        (lane, mise_version, &plan.routing, tools_save_timeout),
    );
    let mut steps = crate::helper_integrity::secure_steps(
        job,
        crate::private_handoff::ci::with_producer(job, plan, budgets, raw),
    );
    let fork_runner = crate::self_hosted::fork_runner(job, plan);
    crate::mbx_v30::insert_prefetch(&mut steps, crate::mbx_v30::prefetch_step(job, plan));
    rewrite_v30_runs(&mut steps, job, plan);
    crate::verdict_steps::qualify_shared(&mut steps);
    let mut env = crate::cargo::hoist_target_dir(job, &mut steps);
    env.extend(crate::mbx_v30::mbx_env(job, plan, fork_runner.as_deref()));
    env.extend(crate::mbx_v30::bun_env(&steps, plan));
    env.extend(crate::cargo_target::mbx_reports_env(job));
    env.extend(SaveGate::of(job).mode_env());
    crate::shared_runs::mark(job, &mut steps);
    let after_lookup = plan.follows_merge_group_lookup(job);
    let rendered = RenderedJob {
        id: job.id.to_string(),
        name: job.name.clone(),
        check_name: crate::selection_name::title(job),
        comment: job.comment.clone(),
        env,
        needs: job.needs.iter().map(ToString::to_string).collect(),
        condition: Some(crate::verdict_steps::job_condition(
            crate::base_steps::audited_lane(
                crate::gate_needs::admission(
                    job.when,
                    job.gate.as_ref(),
                    job.pr,
                    &job.needs,
                    job.skip_after_merge_group.as_ref(),
                    after_lookup,
                ),
                job,
            ),
            job,
        )),
        runs_on: job.runs_on.as_str().to_owned(),
        fork_runner,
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
            .chain(crate::mbx_grant::ticket_outputs(job))
            .chain(lane_outputs(&job.steps))
            .chain(crate::base_steps::public::job_output(&job.steps))
            .collect(),
        cache_mode: crate::cache::saving_mode(job),
        steps,
        ..RenderedJob::default()
    };
    let mut rendered = crate::mise_digest::pin_to_runner_platform(
        crate::private_handoff::ci::shaped(rendered, job, plan, budgets),
        crate::job_helper::release_of(job, plan),
        mise,
    );
    if job.id == MBX_GRANT_JOB {
        for step in &mut rendered.steps {
            step.continue_on_error = true;
            step.continue_on_error_expression = None;
        }
    }
    rendered
}

fn job_steps(
    job: &Job,
    plan: &WorkflowPlan,
    restores: bool,
    audit: bool,
    tests: &Tests,
    (lane, mise_version, routing, tools_save_timeout): (
        CargoLane,
        &str,
        &velnor_model::Routing,
        bool,
    ),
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
                if needs_lint_reads_helper(step)
                    && !crate::job_helper::at_least(job, plan, INPUTS_LINT_READS_HELPER)
                {
                    return None;
                }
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
                    machine: job.machine.as_ref(),
                    privacy_gate: job
                        .steps
                        .iter()
                        .find(|step| step.kind == StepKind::RepositoryPrivacy)
                        .and_then(|step| step.gate.as_ref().or(job.gate.as_ref())),
                    after_setup: after_setup(step, setups),
                    mise_version,
                    tools_save_timeout,
                    off_host: crate::routed::off_host(routing, &step.kind),
                    job,
                    plan,
                };
                let mut rendered = consuming(
                    &step.kind,
                    rendered_steps(step, setup, audit, tests, lane, job, &around),
                );
                if step.private_repo && matches!(step.kind, StepKind::CacheSave(_)) {
                    crate::private_steps::recheck::guard_private_cache_save(
                        &mut rendered,
                        format!("private_recheck_{index}"),
                        false,
                    );
                }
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
pub(super) struct Around<'a> {
    /// The id a compile or audit step gets so a save can wait for it.
    id: Option<&'a str>,
    saved_after: &'a [String],
    chained: bool,
    job_name: Option<&'a str>,
    machine: Option<&'a velnor_model::RunnerLabel>,
    privacy_gate: Option<&'a velnor_model::Gate>,
    after_setup: Vec<String>,
    mise_version: &'a str,
    tools_save_timeout: bool,
    off_host: Option<String>,
    job: &'a Job,
    plan: &'a WorkflowPlan,
}

fn step_bodies(
    step: &Step,
    audit: bool,
    tests: &Tests,
    lane: CargoLane,
    job: &Job,
    around: &Around<'_>,
) -> Vec<RenderedStep> {
    if matches!(step.kind, StepKind::PrivateFetch { .. }) {
        return crate::private_steps::render_many(&step.kind);
    }
    let hoisted = crate::cargo_target::shared_target_dir(job).is_some();
    vec![step_body(
        step,
        audit,
        tests,
        lane,
        around.mise_version,
        (around.job, around.plan),
        (around.tools_save_timeout, hoisted),
    )]
}

fn rendered_steps(
    step: &Step,
    setup: Setup,
    audit: bool,
    tests: &Tests,
    lane: CargoLane,
    job: &Job,
    around: &Around<'_>,
) -> Vec<RenderedStep> {
    let mut rendered = leading_steps(step, audit, lane);
    if let StepKind::DownloadInputsReads { lint_job, .. } = &step.kind {
        rendered.push(crate::artifact_steps::require_lint_reads(lint_job));
    }
    for mut body in step_bodies(step, audit, tests, lane, job, around) {
        if body.id.is_none() {
            body.id = around.id.map(str::to_owned);
        }
        rendered.extend(crate::verdict_steps::with_twin(step, body));
    }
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
        body.timeout_minutes = step.timeout_minutes.or(body.timeout_minutes);
        report_env(step, body, around, setup);
        let extra = crate::verdict_steps::for_body(
            extra_conditions(
                step,
                setup,
                (&around.after_setup, around.off_host.as_deref()),
            ),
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
    attach_plan_reads(step, setup, &mut rendered);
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

fn attach_plan_reads(step: &Step, setup: Setup, rendered: &mut [RenderedStep]) {
    let (Some(plan), StepKind::Cargo(command)) = (&step.reads, &step.kind) else {
        return;
    };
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
