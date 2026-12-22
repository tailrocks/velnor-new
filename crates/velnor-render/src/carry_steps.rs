// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    CARRY_JOB_MINUTES, CARRY_VERDICT_STEP, Job, NO_PULL_REQUEST_RECORD, PrRun, RecordKind, StepKind,
};

use crate::gate::{IS_PULL_REQUEST, pr_parts};
use crate::rules::{RenderedStep, Value};

fn carried_event(carried: PrRun) -> String {
    format!("({})", pr_parts(carried).join(" && "))
}

fn recorded(kind: RecordKind) -> String {
    format!(
        "format('{}', github.event.pull_request.number, github.event.pull_request.base.ref)",
        kind.template()
    )
}

pub(crate) fn record(carried: PrRun) -> RenderedStep {
    RenderedStep {
        name: NO_PULL_REQUEST_RECORD.to_owned(),
        name_expression: Some(format!(
            "${{{{ {} && {} || {IS_PULL_REQUEST} && {} || '{NO_PULL_REQUEST_RECORD}' }}}}",
            carried_event(carried),
            recorded(RecordKind::Carried),
            recorded(RecordKind::Real),
        )),
        run: Some("true".to_owned()),
        ..RenderedStep::generated()
    }
}

pub(crate) fn job_limit(job: &Job) -> Option<String> {
    job.steps.iter().find_map(|step| match &step.kind {
        StepKind::RecordPullRequest { carried } => Some(format!(
            "${{{{ {} && {} || {} }}}}",
            carried_event(*carried),
            CARRY_JOB_MINUTES.max(job.timeout_minutes),
            job.timeout_minutes
        )),
        _ => None,
    })
}

pub(crate) fn carry_required_verdict(check: &str) -> RenderedStep {
    RenderedStep {
        name: CARRY_VERDICT_STEP.to_owned(),
        env: vec![
            (
                "GITHUB_TOKEN".to_owned(),
                Value::Expr("${{ github.token }}".to_owned()),
            ),
            (
                "VELNOR_HEAD_SHA".to_owned(),
                Value::Expr("${{ github.event.pull_request.head.sha }}".to_owned()),
            ),
            (
                "VELNOR_REQUIRED_CHECK".to_owned(),
                Value::Text(check.to_owned()),
            ),
        ],
        run: Some("velnor-ci verdict carry".to_owned()),
        ..RenderedStep::generated()
    }
}
