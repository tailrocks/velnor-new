// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use serde_json::{Value, json};

use super::harness::TOKEN;
use super::server::MockState;

pub(super) fn handle_graphql(state: &mut MockState, bare_repo: &Path, body: &str) -> (u16, String) {
    let parsed: Value = serde_json::from_str(body).unwrap_or(Value::Null);
    let query = parsed["query"].as_str().unwrap_or_default();
    let vars = &parsed["variables"];
    if query.contains("pullRequest(number:") {
        let num = vars["number"].as_u64().unwrap_or(0);
        let oid_override = match &mut state.lag_stale_oid {
            Some((oid, left)) if *left > 0 => {
                *left -= 1;
                Some(oid.clone())
            }
            _ => None,
        };
        let status_override = if state.lag_unknown_polls > 0 {
            state.lag_unknown_polls -= 1;
            Some("UNKNOWN")
        } else {
            None
        };
        if let Some(pull) = state.pulls.iter().find(|p| p.number == num) {
            return (
                200,
                json!({
                    "data": {
                        "repository": {
                            "pullRequest": pull.graphql_json(bare_repo, oid_override, status_override)
                        }
                    }
                })
                .to_string(),
            );
        }
        return (
            200,
            json!({"data": {"repository": {"pullRequest": null}}}).to_string(),
        );
    }
    if query.contains("disablePullRequestAutoMerge") {
        let id = vars["pullRequestId"].as_str().unwrap_or_default();
        if let Some(pull) = state.pulls.iter_mut().find(|p| p.id == id) {
            pull.auto_merge = None;
        }
        return (
            200,
            json!({"data": {"disablePullRequestAutoMerge": {"clientMutationId": null}}})
                .to_string(),
        );
    }
    if query.contains("enablePullRequestAutoMerge") {
        let id = vars["pullRequestId"].as_str().unwrap_or_default();
        if state.flip_clean_on_enable_error {
            if let Some(pull) = state.pulls.iter_mut().find(|p| p.id == id) {
                "CLEAN".clone_into(&mut pull.merge_state_status);
            }
            return (
                200,
                json!({"errors": [{"message": format!("auto merge disabled for {TOKEN}")}]})
                    .to_string(),
            );
        }
        if let Some(pull) = state.pulls.iter_mut().find(|p| p.id == id) {
            pull.auto_merge = Some((
                "SQUASH".to_owned(),
                vars["commitHeadline"].as_str().map(str::to_owned),
                vars["commitBody"].as_str().map(str::to_owned),
            ));
        }
        return (
            200,
            json!({"data": {"enablePullRequestAutoMerge": {"pullRequest": {"id": id}}}})
                .to_string(),
        );
    }
    if query.contains("mergePullRequest") {
        let id = vars["pullRequestId"].as_str().unwrap_or_default();
        let merged = !state.unmerged_direct_merge;
        if merged && let Some(pull) = state.pulls.iter().find(|p| p.id == id) {
            state.merged_pull_numbers.push(pull.number);
        }
        return (
            200,
            json!({"data": {"mergePullRequest": {"pullRequest": {"id": id, "merged": merged}}}})
                .to_string(),
        );
    }
    (404, json!({"message": "unknown graphql"}).to_string())
}
