// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::facts::TestResult;
use crate::job_trust_boundary::violations;

pub(crate) fn fetch_with_the_signing_key(job: &Value, step: &Value) -> bool {
    job.to_string().contains("secrets.sources_signing_key")
        && step["run"]
            .as_str()
            .is_some_and(|run| run.contains("$VELNOR_EXEC\" fetch "))
        && !step["if"]
            .as_str()
            .is_some_and(|condition| condition.contains(".outputs.token != ''"))
}

fn sealing_job(fetch_if: Option<&str>) -> String {
    let mut fetch = serde_json::json!({
        "name": "fetch",
        "run": ". \"$VELNOR_EXEC\" fetch --manifest-path Cargo.toml",
    });
    if let Some(condition) = fetch_if {
        fetch["if"] = serde_json::json!(condition);
    }
    let seal = serde_json::json!({
        "name": "seal",
        "env": { "VELNOR_SOURCES_SIGNING_KEY": "${{ secrets.sources_signing_key }}" },
        "run": ". \"$VELNOR_EXEC\" sources seal",
    });
    serde_json::json!({ "jobs": { "j": { "steps": [fetch, seal] } } }).to_string()
}

#[test]
fn a_fetch_without_a_token_gate_in_the_job_that_holds_the_signing_key_is_repository_code()
-> TestResult {
    assert_eq!(
        violations(&sealing_job(None))?,
        vec!["j: \"seal\" carries a token".to_owned()]
    );
    Ok(())
}

#[test]
fn a_fetch_gated_on_its_own_token_is_not_repository_code() -> TestResult {
    let gated = sealing_job(Some("${{ steps.private-token-a.outputs.token != '' }}"));
    assert_eq!(violations(&gated)?, Vec::<String>::new());
    Ok(())
}
