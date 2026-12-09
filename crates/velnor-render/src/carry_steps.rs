// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::CARRY_VERDICT_STEP;

use crate::rules::{RenderedStep, Value};

pub(crate) fn carry_required_verdict(check: &str, pull_request: bool) -> RenderedStep {
    let mut env = vec![
        (
            "GITHUB_TOKEN".to_owned(),
            Value::Expr("${{ github.token }}".to_owned()),
        ),
        (
            "VELNOR_HEAD_SHA".to_owned(),
            Value::Expr("${{ github.event.pull_request.head.sha }}".to_owned()),
        ),
    ];
    if pull_request {
        env.push((
            "VELNOR_PULL_REQUEST_NUMBER".to_owned(),
            Value::Expr("${{ github.event.pull_request.number }}".to_owned()),
        ));
    }
    env.push((
        "VELNOR_REQUIRED_CHECK".to_owned(),
        Value::Text(check.to_owned()),
    ));
    RenderedStep {
        name: CARRY_VERDICT_STEP.to_owned(),
        env,
        run: Some("velnor-ci verdict carry".to_owned()),
        ..RenderedStep::default()
    }
}
