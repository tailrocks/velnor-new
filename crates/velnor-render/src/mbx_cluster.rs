// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::rules::{RenderedStep, Value};

const SELF_HOSTED_EVENT_ALLOWLIST: &str = "${{ runner.environment == 'self-hosted' && (github.event_name == 'push' || github.event_name == 'merge_group' || github.event_name == 'schedule' || github.event_name == 'workflow_dispatch' || (github.event_name == 'pull_request' && github.event.pull_request.head.repo.full_name == github.repository)) }}";

const URL: &str = "https://mbx-cache.velnor-system.svc:8443";
const AUDIENCE: &str = "mbx-cache";
const WRITES_ON: &str = "${{ github.event_name == 'push' && github.ref == format('refs/heads/{0}', github.event.repository.default_branch) && 'read-write' || 'read-only' }}";

pub(crate) fn mbx_cluster_step() -> RenderedStep {
    RenderedStep {
        name: "Use the cluster mbx cache".to_owned(),
        condition: Some(SELF_HOSTED_EVENT_ALLOWLIST.to_owned()),
        env: vec![("MBX_MODE".to_owned(), Value::Expr(WRITES_ON.to_owned()))],
        run: Some(format!(
            "printf '%s\\n' \"MBX_REMOTE_URL={URL}\" \"MBX_REMOTE_NAMESPACE=$GITHUB_REPOSITORY\" \"MBX_REMOTE_OIDC_AUDIENCE={AUDIENCE}\" \"MBX_REMOTE_MODE=$MBX_MODE\" >> \"$GITHUB_ENV\""
        )),
        ..RenderedStep::default()
    }
}
