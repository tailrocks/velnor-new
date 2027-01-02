// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    Job, RunnerLabel, StepKind, WorkflowPlan, looks_github_hosted, names_known_github_runner,
};

use crate::command::{runs_oxc, shell_spans};
use crate::rules::{RenderedStep, Value};

const MBX_STEP_NAMES: &[&str] = &[
    "Private mbx store",
    "velnor-ci mbx-store",
    "Set up the mbx cache",
    "Use the cluster mbx cache",
    "Keep mbx build-script outputs in target",
    "Read the mbx release from mise.toml",
];
const TOOLS_STEP: &str = "Install tools";
const MISE_STEP: &str = "Install mise";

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

fn hosted_label(label: &str, plan: &WorkflowPlan) -> bool {
    names_known_github_runner(label)
        || looks_github_hosted(label)
        || RunnerLabel::new(label).is_ok_and(|label| plan.hosted_runners.contains(&label))
}

fn non_linux_pool(label: &str) -> bool {
    label
        .to_ascii_lowercase()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|word| matches!(word, "mac" | "macos" | "osx" | "darwin" | "windows"))
}

pub(crate) fn mbx_env(
    job: &Job,
    plan: &WorkflowPlan,
    fork_runner: Option<&str>,
) -> Vec<(String, Value)> {
    if !uses_mbx(job) || !plan.mbx_scheduler {
        return Vec::new();
    }
    let text = |key: &str, value: &str| (key.to_owned(), Value::Text(value.to_owned()));
    let mut env = vec![
        text("MBX_SCHEDULER", "1"),
        text("MBX_SCHEDULER_PRESSURE", "1"),
    ];
    let runner = job.runs_on.as_str();
    let hosted_fallback = fork_runner.is_some_and(|label| hosted_label(label, plan));
    if let Some(linker) = plan.mbx_linker.as_deref()
        && !hosted_label(runner, plan)
        && !hosted_fallback
        && !non_linux_pool(runner)
    {
        env.push(text("MBX_LINKER", linker));
    }
    env
}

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

pub(crate) fn insert_prefetch(steps: &mut Vec<RenderedStep>, prefetch: Option<RenderedStep>) {
    let Some(mut prefetch) = prefetch else {
        return;
    };
    let Some(at) = steps.iter().rposition(|step| {
        MBX_STEP_NAMES.contains(&step.name.as_str())
            || step.name == TOOLS_STEP
            || step.name == MISE_STEP
    }) else {
        return;
    };
    prefetch.condition.clone_from(&steps[at].condition);
    steps.insert(at + 1, prefetch);
}

fn mentions_bun(command: &str) -> bool {
    command
        .split(|character: char| {
            !(character.is_ascii_alphanumeric() || matches!(character, '_' | '-' | '/'))
        })
        .any(|token| {
            token.eq_ignore_ascii_case("bun") || token.to_ascii_lowercase().ends_with("/bun")
        })
}

pub(crate) fn bun_env(steps: &[RenderedStep], plan: &WorkflowPlan) -> Vec<(String, Value)> {
    let runs_bun = steps.iter().any(|step| {
        step.run
            .as_deref()
            .is_some_and(|run| runs_oxc(run) || mentions_bun(run))
            || mentions_bun(&step.name)
    });
    if !runs_bun || plan.bun_env.is_empty() {
        return Vec::new();
    }
    plan.bun_env
        .iter()
        .map(|(key, value)| (key.clone(), Value::Text(value.clone())))
        .collect()
}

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

pub(crate) fn with_bun_caps(run: &str, plan: &WorkflowPlan) -> String {
    let Some(parallel) = plan.bun_test_parallel else {
        return run.to_owned();
    };
    if run.contains("--max-concurrency") {
        return run.to_owned();
    }
    let caps = format!(" --parallel={parallel} --max-concurrency={parallel}");
    let mut insertions = Vec::new();
    for segment in shell_spans(run) {
        let Some(position) = segment.iter().position(|(token, _, _)| {
            token.rsplit('/').next() == Some("bun") && !token.contains("helper-gates-bun")
        }) else {
            continue;
        };
        let mut index = position + 1;
        while let Some((token, _, end)) = segment.get(index) {
            if token == "test" {
                insertions.push(*end);
                break;
            }
            if matches!(token.as_str(), "--cwd" | "--config" | "-c" | "--env-file") {
                index += 2;
                continue;
            }
            if token.starts_with('-') {
                index += 1;
                continue;
            }
            break;
        }
    }
    let mut out = run.to_owned();
    insertions.sort_unstable();
    insertions.dedup();
    for at in insertions.into_iter().rev() {
        out.insert_str(at, &caps);
    }
    out
}
