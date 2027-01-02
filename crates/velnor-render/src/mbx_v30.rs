// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

//! `v30.0` job-level environment and the `mbx prefetch` step emitted on top of
//! the existing mbx store/remote/grant steps.

use velnor_model::{Job, MBX_SHIM_MODE, StepKind, WorkflowPlan, names_known_github_runner};

use crate::rules::{RenderedStep, Value};

const MBX_STEP_NAMES: &[&str] = &[
    "Private mbx store",
    "velnor-ci mbx-store",
    "Set up the mbx cache",
    "Use the cluster mbx cache",
    "Keep mbx build-script outputs in target",
    "Read the mbx release from mise.toml",
];

fn uses_mbx(job: &Job) -> bool {
    job.steps.iter().any(|step| {
        matches!(
            step.kind,
            StepKind::MbxPrivate
                | StepKind::MbxStore
                | StepKind::MbxRemote { .. }
                | StepKind::MbxRedeem
                | StepKind::MbxOutDirs
                | StepKind::MbxPin
        )
    })
}

/// Job-level env of an mbx job: the Cargo shim, the cgroup-aware scheduler and
/// the native linker on Linux self-hosted pools. The remote cache mode is
/// decided by the existing grant/redeem steps, never by a branch in the
/// workflow expression, so no `MBX_REMOTE_MODE` is emitted here.
pub(crate) fn mbx_env(job: &Job, plan: &WorkflowPlan) -> Vec<(String, Value)> {
    if !uses_mbx(job) || !plan.mbx_scheduler {
        return Vec::new();
    }
    let text = |key: &str, value: &str| (key.to_owned(), Value::Text(value.to_owned()));
    let mut env = vec![
        text(MBX_SHIM_MODE, "1"),
        text("MBX_SCHEDULER", "1"),
        text("MBX_SCHEDULER_PRESSURE", "1"),
    ];
    if let Some(linker) = plan.mbx_linker.as_deref()
        && !names_known_github_runner(job.runs_on.as_str())
    {
        env.push(text("MBX_LINKER", linker));
    }
    env
}

/// `mbx prefetch check --workspace`, placed after the job's mbx setup steps.
/// Predictions are keyed by `Cargo.lock`, so the Cargo subcommand only finds
/// the workspace; the step is best-effort and never fails the lane.
pub(crate) fn prefetch_step(job: &Job, plan: &WorkflowPlan) -> Option<RenderedStep> {
    if !plan.mbx_prefetch || !uses_mbx(job) {
        return None;
    }
    Some(RenderedStep {
        name: "Prefetch the mbx cache".to_owned(),
        continue_on_error: true,
        run: Some("mbx prefetch check --workspace".to_owned()),
        ..RenderedStep::generated()
    })
}

/// Inserts the prefetch step right after the last mbx setup step.
pub(crate) fn insert_prefetch(steps: &mut Vec<RenderedStep>, prefetch: Option<RenderedStep>) {
    let Some(prefetch) = prefetch else {
        return;
    };
    let Some(at) = steps
        .iter()
        .rposition(|step| MBX_STEP_NAMES.contains(&step.name.as_str()))
    else {
        return;
    };
    steps.insert(at + 1, prefetch);
}

fn mentions_oxc(command: &str) -> bool {
    command
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/')))
        .any(|token| {
            token == "tsrs"
                || token == "oxlint"
                || token == "oxlint-tsgolint"
                || token == "oxfmt"
                || token.ends_with("/oxlint")
        })
}

fn mentions_bun(command: &str) -> bool {
    command
        .split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '/')))
        .any(|token| token == "bun" || token.ends_with("/bun"))
}

/// Job-level env of a Bun/TS job: `TSRS_FAST=0`, `OXLINT_THREADS=4` and
/// `RAYON_NUM_THREADS=4` (the `tsrs-lint` Rayon pool is sized separately from
/// `oxlint --threads`).
pub(crate) fn bun_env(steps: &[RenderedStep], plan: &WorkflowPlan) -> Vec<(String, Value)> {
    let runs_bun = steps.iter().any(|step| {
        step.run.as_deref().is_some_and(|run| {
            mentions_oxc(run) || mentions_bun(run) || step.name.to_ascii_lowercase().contains("bun")
        })
    });
    if !runs_bun {
        return Vec::new();
    }
    plan.bun_env
        .iter()
        .map(|(key, value)| (key.clone(), Value::Text(value.clone())))
        .collect()
}

/// Wraps a non-Cargo C/C++ build command (`cmake`, `make`, `ninja`, `meson`)
/// with `mbx exec` so its compilations share the mbx action store. The
/// project root defaults to the checkout.
pub(crate) fn with_mbx_exec(run: &str, job: &Job) -> String {
    let trimmed = run.trim_start_matches(['\'', '"']);
    let Some(word) = trimmed.split_whitespace().next() else {
        return run.to_owned();
    };
    let command = word.rsplit('/').next().unwrap_or(word);
    let native = matches!(command, "cmake" | "make" | "gmake" | "ninja" | "meson");
    if !native || !uses_mbx(job) || run.contains("mbx exec ") {
        return run.to_owned();
    }
    format!("mbx exec {run}")
}

/// Appends the Bun concurrency caps to a plain `bun test` invocation; other
/// commands are left untouched.
pub(crate) fn with_bun_caps(run: &str, plan: &WorkflowPlan) -> String {
    if plan.bun_env.is_empty()
        || (!run.contains("bun test") && !run.contains("bun --no-env-file test"))
    {
        return run.to_owned();
    }
    if run.contains("--max-concurrency") {
        return run.to_owned();
    }
    let caps = format!(
        " --parallel={0} --max-concurrency={0}",
        plan.bun_test_parallel
    );
    run.replacen(" test", &format!(" test{caps}"), 1)
}
