// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;
use serde_json::json;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use super::support::{
    JOB_ID, PLAN_ID, Scripted, TestServer, immediate_run_service, run_service_url, scripted,
};

const RENEW_PATH: &str = "/run/jobs/123/renewjob";

#[tokio::test]
async fn renew_job_retries_a_transient_failure_and_then_renews() -> Result<()> {
    let server = TestServer::start().await?;
    server.respond(
        "POST",
        RENEW_PATH,
        scripted(vec![
            Scripted::Text(500, "temporary"),
            Scripted::Json(200, json!({"lockedUntil": "2026-11-27T12:00:00Z"})),
        ]),
    )?;

    let renewed = immediate_run_service()?
        .renew_job(&run_service_url(&server), PLAN_ID, JOB_ID)
        .await?;

    assert_eq!(
        renewed.locked_until,
        OffsetDateTime::parse("2026-11-27T12:00:00Z", &Rfc3339)?
    );
    assert_eq!(server.requests_to("POST", RENEW_PATH)?.len(), 2);
    Ok(())
}
