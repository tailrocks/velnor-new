// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{CargoCommand, Job, RepoPath, StepKind, When};

use crate::rules::{RenderedStep, Value};
use crate::save_gate::SaveGate;

pub(crate) fn hoist_target_dir(job: &Job, steps: &mut [RenderedStep]) -> Vec<(String, Value)> {
    let Some(target) = shared_target_dir(job) else {
        return Vec::new();
    };
    let hoisted = target_dir_env(target);
    for step in steps {
        step.env.retain(|entry| *entry != hoisted);
    }
    vec![hoisted]
}

pub(crate) fn shared_target_dir(job: &Job) -> Option<&RepoPath> {
    if job.steps.iter().any(|step| {
        matches!(
            step.kind,
            StepKind::Cargo(CargoCommand::NextestRunArchive { .. })
        ) || matches!(step.when, When::Folded | When::FoldedVerifiedTools)
    }) {
        return None;
    }
    let mut building = job
        .steps
        .iter()
        .filter(|step| matches!(&step.kind, StepKind::Cargo(command) if command.builds()));
    let first = building.next()?;
    let target = first.target_dir.as_ref()?;
    let one_root = building
        .all(|step| step.target_dir.as_ref() == Some(target) && step.directory == first.directory)
        && job
            .steps
            .iter()
            .all(|step| step.directory.is_none() || step.directory == first.directory);
    one_root.then_some(target)
}

pub(crate) fn target_dir_env(target: &RepoPath) -> (String, Value) {
    (
        "CARGO_TARGET_DIR".to_owned(),
        Value::Expr(format!(
            "${{{{ github.workspace }}}}/{}",
            target.as_str().replace("${{", "${{ '${{' }}")
        )),
    )
}

pub(crate) fn mbx_reports_env(job: &Job) -> Option<(String, Value)> {
    (job.mbx_stats == velnor_model::MbxStats::Reports).then(|| {
        (
            "VELNOR_MBX_REPORTS".to_owned(),
            Value::Text("true".to_owned()),
        )
    })
}

const SECRET_REFERENCES: [&str; 3] = ["secrets.", "github.token", "app-token"];

fn carries_secret(value: &Value) -> bool {
    let text = match value {
        Value::Text(text) | Value::Expr(text) | Value::BoundedExpr { text, .. } => text,
        Value::Int(_) | Value::Bool(_) => return false,
    };
    SECRET_REFERENCES
        .iter()
        .any(|reference| text.contains(reference))
}

pub(crate) fn without_secrets(env: Vec<(String, Value)>) -> Vec<(String, Value)> {
    env.into_iter()
        .filter(|(_, value)| !carries_secret(value))
        .collect()
}

pub(crate) fn job_env(job: &Job, steps: &mut [RenderedStep]) -> Vec<(String, Value)> {
    let mut env = hoist_target_dir(job, steps);
    env.extend(mbx_reports_env(job));
    env.extend(SaveGate::of(job).mode_env());
    without_secrets(env)
}

#[cfg(test)]
#[path = "cargo_target_tests.rs"]
mod tests;
