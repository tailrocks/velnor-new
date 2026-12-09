// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_resource_probe::workflow_ref::strip_known_revision;

use super::{RepositoryTarget, WorkflowRun, WorkflowRunError, get_json, repository_path};
use crate::session::Transport;

const DIRECTORY: &str = ".github/workflows/";
const MAX_PATH_BYTES: usize = 512;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedWorkflow {
    id: i64,
    path: String,
}

impl VerifiedWorkflow {
    #[must_use]
    pub const fn id(&self) -> i64 {
        self.id
    }

    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }
}

#[derive(Deserialize)]
struct WorkflowBody {
    id: i64,
    path: String,
}

pub fn get_workflow<T>(
    transport: &mut T,
    repository: RepositoryTarget<'_>,
    workflow_id: i64,
    token: &str,
) -> Result<VerifiedWorkflow, WorkflowRunError>
where
    T: Transport + ?Sized,
{
    if workflow_id <= 0 {
        return Err(WorkflowRunError::InvalidRequest);
    }
    let tail = format!("actions/workflows/{workflow_id}");
    let path = repository_path(repository.owner, repository.name, &tail)?;
    let body: WorkflowBody = get_json(transport, path, token)?;
    if body.id != workflow_id || !workflow_path(&body.path) {
        return Err(WorkflowRunError::Malformed);
    }
    Ok(VerifiedWorkflow {
        id: body.id,
        path: body.path,
    })
}

fn workflow_path(path: &str) -> bool {
    path.starts_with(DIRECTORY)
        && path.len() <= MAX_PATH_BYTES
        && path
            .split('/')
            .all(|part| !part.is_empty() && !matches!(part, "." | ".."))
        && !path.bytes().any(|byte| byte.is_ascii_control())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootWorkflowPath {
    path: String,
    appended_revision: Option<String>,
}

impl RootWorkflowPath {
    #[must_use]
    pub fn from_run(
        workflow: VerifiedWorkflow,
        run: &WorkflowRun,
        repository: RepositoryTarget<'_>,
        known_revisions: &[&str],
    ) -> Option<Self> {
        let run_path = run.path.strip_prefix("./").unwrap_or(&run.path);
        let own_prefix = format!("{}/{}/", repository.owner, repository.name);
        let run_path = run_path.strip_prefix(&own_prefix).unwrap_or(run_path);
        if run_path == workflow.path {
            return Some(Self {
                path: workflow.path,
                appended_revision: None,
            });
        }
        let head = run.head_branch.as_deref().unwrap_or_default();
        let head_forms = [format!("refs/heads/{head}"), format!("refs/tags/{head}")];
        let appended = known_revisions
            .iter()
            .copied()
            .chain([head])
            .chain(head_forms.iter().map(String::as_str))
            .find(|revision| {
                strip_known_revision(run_path, &[revision]) == Some(workflow.path.as_str())
            })?;
        Some(Self {
            path: workflow.path,
            appended_revision: Some(appended.to_owned()),
        })
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.path
    }

    #[must_use]
    pub fn appended_revision(&self) -> Option<&str> {
        self.appended_revision.as_deref()
    }
}
