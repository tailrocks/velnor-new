// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{Job, MBX_GRANT_JOB, MBX_TICKET_OUTPUT, StepKind};

use crate::rules::{RenderedStep, Value};

pub(crate) const GRANT_STEP: &str = "grant";

const EVENT_ALLOWLIST: &str = "${{ github.event_name == 'push' || github.event_name == 'merge_group' || github.event_name == 'schedule' || github.event_name == 'workflow_dispatch' || (github.event_name == 'pull_request' && github.event.pull_request.head.repo.full_name == github.repository) }}";

const URL: &str = "https://mbx-cache.velnor-system.svc:8443";
const AUDIENCE: &str = "mbx-cache";

fn ticket() -> String {
    format!("needs.{MBX_GRANT_JOB}.outputs.{MBX_TICKET_OUTPUT}")
}

pub(crate) fn mbx_grant_step() -> RenderedStep {
    RenderedStep {
        id: Some(GRANT_STEP.to_owned()),
        name: "Request the mbx cache ticket".to_owned(),
        condition: Some(EVENT_ALLOWLIST.to_owned()),
        continue_on_error: true,
        run: Some(format!("velnor-ci mbx-grant --audience {AUDIENCE}")),
        ..RenderedStep::generated()
    }
}

pub(crate) fn mbx_redeem_step() -> RenderedStep {
    RenderedStep {
        name: "Use the cluster mbx cache".to_owned(),
        condition: Some(format!(
            "${{{{ runner.environment == 'self-hosted' && {} != '' }}}}",
            ticket()
        )),
        continue_on_error: true,
        env: vec![(
            "MBX_TICKET".to_owned(),
            Value::Expr(format!("${{{{ {} }}}}", ticket())),
        )],
        run: Some(format!("velnor-ci mbx-redeem --url {URL}")),
        ..RenderedStep::generated()
    }
}

pub(crate) fn ticket_outputs(job: &Job) -> Vec<(String, String)> {
    job.steps
        .iter()
        .any(|step| step.kind == StepKind::MbxGrant)
        .then(|| {
            (
                MBX_TICKET_OUTPUT.to_owned(),
                format!("${{{{ steps.{GRANT_STEP}.outputs.{MBX_TICKET_OUTPUT} }}}}"),
            )
        })
        .into_iter()
        .collect()
}
