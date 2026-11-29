// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::workflow_run::{HookSourceError, WorkflowRunError};

use super::SourceFault;
use crate::error::HostError;

#[test]
fn an_unreadable_response_is_retryable() {
    let retryable = SourceFault::Retryable("source_api_unavailable");

    assert_eq!(SourceFault::lookup(WorkflowRunError::Malformed), retryable);
    assert_eq!(
        SourceFault::lookup(WorkflowRunError::ResponseTooLarge),
        retryable
    );
    assert_eq!(
        SourceFault::compare(HookSourceError::Api(WorkflowRunError::Malformed)),
        retryable
    );
    assert_eq!(
        SourceFault::lookup(WorkflowRunError::HttpStatus(404)),
        SourceFault::Final(HostError::Identity)
    );
}
