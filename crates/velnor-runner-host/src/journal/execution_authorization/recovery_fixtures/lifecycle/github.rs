// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::{Exchange, Method, SessionRequest, Transport, TransportFail};

#[derive(Clone, Copy)]
pub(crate) enum WorkflowContent {
    Approved,
    Modified,
}

pub(super) struct GitHub {
    content: WorkflowContent,
}

impl GitHub {
    pub(super) const fn new(content: WorkflowContent) -> Self {
        Self { content }
    }

    const fn blob_sha(&self) -> &'static str {
        match self.content {
            WorkflowContent::Approved => APPROVED_BLOB_SHA,
            WorkflowContent::Modified => MODIFIED_BLOB_SHA,
        }
    }

    fn blob_path(&self) -> String {
        format!("/repos/owner/repo/git/blobs/{}", self.blob_sha())
    }

    const fn workflows_tree(&self) -> &'static str {
        match self.content {
            WorkflowContent::Approved => APPROVED_WORKFLOWS_TREE,
            WorkflowContent::Modified => MODIFIED_WORKFLOWS_TREE,
        }
    }

    const fn blob(&self) -> &'static str {
        match self.content {
            WorkflowContent::Approved => APPROVED_BLOB,
            WorkflowContent::Modified => MODIFIED_BLOB,
        }
    }
}

impl Transport for GitHub {
    fn exchange(&mut self, request: &SessionRequest) -> Result<Exchange, TransportFail> {
        let body = match request.path.as_str() {
            RUN_PATH | ATTEMPT_PATH => RUN,
            WORKFLOW_PATH => WORKFLOW,
            REPOSITORY_PATH => REPOSITORY,
            COMMIT_PATH => COMMIT,
            ROOT_TREE_PATH => ROOT_TREE,
            GITHUB_TREE_PATH => GITHUB_TREE,
            WORKFLOWS_TREE_PATH => self.workflows_tree(),
            _ if request.path == self.blob_path() => self.blob(),
            _ => {
                return Ok(Exchange {
                    status: 404,
                    body: b"{}".to_vec(),
                });
            }
        };
        assert_eq!(request.method, Method::Get);
        Ok(Exchange {
            status: 200,
            body: body.as_bytes().to_vec(),
        })
    }
}

const RUN_PATH: &str = "/repos/owner/repo/actions/runs/1";
const ATTEMPT_PATH: &str = "/repos/owner/repo/actions/runs/1/attempts/1";
const WORKFLOW_PATH: &str = "/repos/owner/repo/actions/workflows/9";
const REPOSITORY_PATH: &str = "/repos/owner/repo";
const COMMIT_PATH: &str = "/repos/owner/repo/git/commits/1111111111111111111111111111111111111111";
const ROOT_TREE_PATH: &str = "/repos/owner/repo/git/trees/2222222222222222222222222222222222222222";
const GITHUB_TREE_PATH: &str =
    "/repos/owner/repo/git/trees/3333333333333333333333333333333333333333";
const WORKFLOWS_TREE_PATH: &str =
    "/repos/owner/repo/git/trees/4444444444444444444444444444444444444444";
const APPROVED_BLOB_SHA: &str = "249326157a2ae595fcce26b1d4da5aea004769d2";
const MODIFIED_BLOB_SHA: &str = "fe552df9a426656bc7659e2a8a0c9ed43efd8154";

const REPOSITORY: &str =
    r#"{"id":42,"name":"repo","full_name":"owner/repo","private":true,"owner":{"login":"owner"}}"#;
const RUN: &str = r#"{"id":1,"event":"push","path":".github/workflows/ci.yml","head_branch":"main","head_sha":"1111111111111111111111111111111111111111","workflow_id":9,"run_attempt":1,"repository":{"id":42,"name":"repo","full_name":"owner/repo","private":true,"owner":{"login":"owner"}}}"#;
const WORKFLOW: &str = r#"{"id":9,"path":".github/workflows/ci.yml"}"#;
const COMMIT: &str = r#"{"sha":"1111111111111111111111111111111111111111","message":"tested","tree":{"sha":"2222222222222222222222222222222222222222"},"parents":[]}"#;
const ROOT_TREE: &str = r#"{"sha":"2222222222222222222222222222222222222222","tree":[{"path":".github","mode":"040000","type":"tree","sha":"3333333333333333333333333333333333333333"}],"truncated":false}"#;
const GITHUB_TREE: &str = r#"{"sha":"3333333333333333333333333333333333333333","tree":[{"path":"workflows","mode":"040000","type":"tree","sha":"4444444444444444444444444444444444444444"}],"truncated":false}"#;
const APPROVED_WORKFLOWS_TREE: &str = r#"{"sha":"4444444444444444444444444444444444444444","tree":[{"path":"ci.yml","mode":"100644","type":"blob","sha":"249326157a2ae595fcce26b1d4da5aea004769d2","size":101}],"truncated":false}"#;
const MODIFIED_WORKFLOWS_TREE: &str = r#"{"sha":"4444444444444444444444444444444444444444","tree":[{"path":"ci.yml","mode":"100644","type":"blob","sha":"fe552df9a426656bc7659e2a8a0c9ed43efd8154","size":113}],"truncated":false}"#;
const APPROVED_BLOB: &str = r#"{"sha":"249326157a2ae595fcce26b1d4da5aea004769d2","encoding":"base64","size":101,"content":"bmFtZTogQ0kKb246IHB1c2gKam9iczoKICBidWlsZDoKICAgIHJ1bnMtb246IHVidW50dS0yNi4wNAogICAgc3RlcHM6CiAgICAgIC0gcnVuOiBjYXJnbyBuZXh0ZXN0IHJ1bgo="}"#;
const MODIFIED_BLOB: &str = r#"{"sha":"fe552df9a426656bc7659e2a8a0c9ed43efd8154","encoding":"base64","size":113,"content":"bmFtZTogQ0kKb246IHB1c2gKam9iczoKICBidWlsZDoKICAgIHJ1bnMtb246IHVidW50dS0yNi4wNAogICAgc3RlcHM6CiAgICAgIC0gcnVuOiBjYXJnbyBuZXh0ZXN0IHJ1biAtLXdvcmtzcGFjZQo="}"#;
