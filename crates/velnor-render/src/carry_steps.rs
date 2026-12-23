// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{CARRY_VERDICT_STEP, NO_PULL_REQUEST_RECORD, PrRun, RecordKind};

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
