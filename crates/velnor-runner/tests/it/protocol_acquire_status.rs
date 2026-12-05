// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, bail};
use serde_json::json;
use velnor_runner::exec::JobCancel;
use velnor_runner::protocol::{
    AcquireJobOutcome, RetryDelays, acquire_job, is_transient_acquire_error,
};

use super::protocol_acquire_renew::{acquire, acquired_job};
use super::support::{
    JOB_ID, Scripted, TOKEN, TestServer, foreign_source_error, run_service_url, scripted,
};

const ACQUIRE_PATH: &str = "/run/jobs/123/acquirejob";
const UPSTREAM_ATTEMPTS: usize = 5;

#[tokio::test]
async fn a_4xx_acquire_status_is_terminal() -> Result<()> {
    let server = TestServer::start().await?;
    for (name, script) in [
        (
            "a 400",
            vec![Scripted::Json(400, json!({"message": "bad"}))],
        ),
        ("a 403", vec![Scripted::Text(403, "forbidden")]),
        (
            "a 404 from another source",
            vec![Scripted::Json(404, foreign_source_error(404))],
        ),
        (
            "a 404 without a source",
            vec![Scripted::Json(404, json!({"statusCode": 404}))],
        ),
        ("a plain-text 404", vec![Scripted::Text(404, "not found")]),
        (
            "a 409 from another source",
            vec![Scripted::Json(409, foreign_source_error(409))],
        ),
    ] {
        server.reset()?;
        server.respond("POST", ACQUIRE_PATH, scripted(script))?;

        let error = acquire(&server, "Linux")
            .await
            .err()
            .with_context(|| format!("{name}: must fail"))?;

        assert!(!is_transient_acquire_error(&error), "{name}: {error:#}");
        assert_eq!(server.requests_to("POST", ACQUIRE_PATH)?.len(), 1, "{name}");
    }
    Ok(())
}

#[tokio::test]
async fn a_401_a_408_a_429_and_a_5xx_acquire_status_is_retried() -> Result<()> {
    let server = TestServer::start().await?;
    for status in [401, 408, 429, 500, 502, 503, 504] {
        server.reset()?;
        server.respond(
            "POST",
            ACQUIRE_PATH,
            scripted(vec![Scripted::Json(status, json!({"message": "later"}))]),
        )?;

        let error = acquire(&server, "Linux")
            .await
            .err()
            .with_context(|| format!("{status}: must fail"))?;

        assert!(is_transient_acquire_error(&error), "{status}: {error:#}");
        assert_eq!(
            server.requests_to("POST", ACQUIRE_PATH)?.len(),
            UPSTREAM_ATTEMPTS,
            "{status}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn a_401_acquire_is_retried_with_a_fresh_token_and_then_acquires() -> Result<()> {
    let server = TestServer::start().await?;
    server.respond(
        "POST",
        ACQUIRE_PATH,
        scripted(vec![
            Scripted::Text(401, "unauthorized"),
            Scripted::Json(200, acquired_job()),
        ]),
    )?;
    let exchanges = AtomicUsize::new(0);

    let outcome = acquire_job(
        RetryDelays::IMMEDIATE,
        &run_service_url(&server),
        "broker-message",
        "Linux",
        None,
        &JobCancel::new(),
        || async {
            let attempt = exchanges.fetch_add(1, Ordering::SeqCst);
            Ok(format!("{TOKEN}-{attempt}"))
        },
    )
    .await?;

    let AcquireJobOutcome::Acquired(job) = outcome else {
        bail!("expected an acquired job");
    };
    assert_eq!(job.raw.expose()["jobId"], JOB_ID);
    assert_eq!(exchanges.load(Ordering::SeqCst), 2);
    let requests = server.requests_to("POST", ACQUIRE_PATH)?;
    for (attempt, request) in requests.iter().enumerate() {
        assert_eq!(
            request.header("authorization"),
            Some(format!("Bearer {TOKEN}-{attempt}").as_str())
        );
    }
    assert_eq!(requests.len(), 2);
    Ok(())
}
