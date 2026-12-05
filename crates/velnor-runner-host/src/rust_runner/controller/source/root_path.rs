// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::workflow_run::WorkflowRun;

use crate::error::HostError;

pub(super) fn root_workflow_path(
    run: &WorkflowRun,
    repository: &str,
    event_ref: &str,
) -> Result<String, HostError> {
    const DIRECTORY: &str = ".github/workflows/";
    let queue_branch = run
        .head_branch
        .as_deref()
        .filter(|_| event_ref.starts_with("refs/merge-queue/"))
        .unwrap_or_default();
    let path = velnor_resource_probe::workflow_ref::trim_revision(
        &run.path,
        &[
            event_ref,
            event_ref
                .strip_prefix("refs/heads/")
                .or_else(|| event_ref.strip_prefix("refs/tags/"))
                .unwrap_or_default(),
            queue_branch,
        ],
    );
    let path = path.strip_prefix("./").unwrap_or(path);
    let path = path.strip_prefix(&format!("{repository}/")).unwrap_or(path);
    path.strip_prefix(DIRECTORY).ok_or(HostError::Identity)?;
    Ok(path.to_owned())
}
