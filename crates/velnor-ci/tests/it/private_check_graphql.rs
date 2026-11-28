// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::json;

use crate::private_check::{
    BASE_SHA, GROUP_SHA, OTHER_SHA, Outcome, check_graphql, graphql_entries,
};

type TestResult = Result<(), Box<dyn Error>>;

fn refused(outcome: &Outcome) {
    assert!(outcome.output.status.success(), "{:?}", outcome.output);
    assert_eq!(outcome.written, "allowed=false\n");
}

#[test]
fn a_graphql_entry_with_another_head_commit_is_refused() -> TestResult {
    let outcome = check_graphql("pg-head", &graphql_entries(42, OTHER_SHA, BASE_SHA))?;
    refused(&outcome);
    assert!(String::from_utf8_lossy(&outcome.output.stderr).contains("head commit"));
    Ok(())
}

#[test]
fn a_graphql_entry_with_another_base_commit_is_refused() -> TestResult {
    let outcome = check_graphql("pg-base", &graphql_entries(42, GROUP_SHA, OTHER_SHA))?;
    refused(&outcome);
    assert!(String::from_utf8_lossy(&outcome.output.stderr).contains("base commit"));
    Ok(())
}

#[test]
fn a_graphql_entry_for_another_pull_request_is_refused() -> TestResult {
    let outcome = check_graphql("pg-number", &graphql_entries(43, GROUP_SHA, BASE_SHA))?;
    refused(&outcome);
    assert!(String::from_utf8_lossy(&outcome.output.stderr).contains("#42"));
    Ok(())
}

#[test]
fn a_merge_queue_that_graphql_does_not_list_is_refused() -> TestResult {
    let unlisted = [
        json!({"data": {"repository": {"mergeQueue": null}}}),
        json!({"data": {"repository": {"mergeQueue": {"entries": {"totalCount": 0, "nodes": []}}}}}),
        json!({"data": {"repository": {"mergeQueue": {"entries": {"totalCount": 101, "nodes": []}}}}}),
    ];
    for (index, body) in unlisted.iter().enumerate() {
        let outcome = check_graphql(&format!("pg-unlisted-{index}"), &body.to_string())?;
        refused(&outcome);
    }
    Ok(())
}

#[test]
fn a_graphql_error_is_refused() -> TestResult {
    let body = json!({
        "errors": [{"message": "Resource not accessible by integration"}],
        "data": {"repository": null},
    });
    let outcome = check_graphql("pg-error", &body.to_string())?;
    refused(&outcome);
    assert!(String::from_utf8_lossy(&outcome.output.stderr).contains("Resource not accessible"));
    Ok(())
}

#[test]
fn a_graphql_errors_field_that_is_not_an_array_is_refused() -> TestResult {
    let mut answer: serde_json::Value =
        serde_json::from_str(&graphql_entries(42, GROUP_SHA, BASE_SHA))?;
    answer["errors"] = json!("rate limited");
    let outcome = check_graphql("pg-errors-string", &answer.to_string())?;
    refused(&outcome);
    assert!(String::from_utf8_lossy(&outcome.output.stderr).contains("rate limited"));
    Ok(())
}

#[test]
fn a_merge_queue_larger_than_the_authenticated_window_is_refused() -> TestResult {
    let mut nodes: Vec<_> = (1000..1099)
        .map(|number| json!({"pullRequest": {"number": number}, "headCommit": {"oid": OTHER_SHA}, "baseCommit": {"oid": BASE_SHA}}))
        .collect();
    nodes.push(json!({"pullRequest": {"number": 42}, "headCommit": {"oid": GROUP_SHA}, "baseCommit": {"oid": BASE_SHA}}));
    let body = json!({"data": {"repository": {"mergeQueue": {"entries": {"totalCount": 101, "nodes": nodes}}}}});
    let outcome = check_graphql("pg-window", &body.to_string())?;
    refused(&outcome);
    assert!(String::from_utf8_lossy(&outcome.output.stderr).contains("more than the 100"));
    Ok(())
}
