// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Duration;

use anyhow::Result;
use serde_json::Value;
use velnor_runner::exec::JobResult;
use velnor_runner::lifecycle::LifecycleOutcome;

use super::lifecycle_support::{fixture_job, run};
use super::support::mock_github::{
    Behavior, JOB_LOG_BLOB, MockGithub, STEP_LOG_BLOB, SUMMARY_BLOB,
};

pub(super) fn has_logs_dropped_annotation(complete: &Value) -> bool {
    complete["annotations"].as_array().is_some_and(|notes| {
        notes.iter().any(|note| {
            note["message"].as_str().is_some_and(|text| {
                text.contains("Some logs were not uploaded in time and were dropped")
            })
        })
    })
}

async fn completion_when_only_this_blob_fails(fixture: &str, blob: &'static str) -> Result<Value> {
    let behavior = Behavior {
        failing_blob: Some(blob),
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job(fixture, None)?, behavior).await?;

    let outcome = run(&mock, Duration::from_millis(200)).await?;

    assert_eq!(outcome, LifecycleOutcome::Completed(JobResult::Succeeded));
    assert!(!mock.requests_to("PUT", blob)?.is_empty());
    mock.complete_request()
}

#[tokio::test]
async fn lifecycle_flags_dropped_logs_when_only_the_step_log_upload_fails() -> Result<()> {
    let complete = completion_when_only_this_blob_fails("hello", STEP_LOG_BLOB).await?;

    assert!(has_logs_dropped_annotation(&complete), "{complete}");
    Ok(())
}

#[tokio::test]
async fn lifecycle_flags_dropped_logs_when_only_the_job_log_upload_fails() -> Result<()> {
    let complete = completion_when_only_this_blob_fails("hello", JOB_LOG_BLOB).await?;

    assert!(has_logs_dropped_annotation(&complete), "{complete}");
    Ok(())
}

#[tokio::test]
async fn lifecycle_does_not_flag_dropped_logs_when_only_the_step_summary_upload_fails() -> Result<()>
{
    let complete = completion_when_only_this_blob_fails("step-summary", SUMMARY_BLOB).await?;

    assert!(!has_logs_dropped_annotation(&complete), "{complete}");
    Ok(())
}
