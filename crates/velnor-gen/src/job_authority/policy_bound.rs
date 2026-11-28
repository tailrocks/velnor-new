// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Map, Value, json};
use velnor_model::JobAuthorityLimit;

use super::{JobAuthorityError, inventory::Workflow, limits::within};

const CONNECTION_ID_BYTES: usize = 64;
const SHA256_BYTES: usize = 64;
const SOURCE_SHA_BYTES: usize = 40;

fn text(length: usize) -> String {
    "0".repeat(length)
}

fn refs(context: &Value) -> Vec<String> {
    let listed = |key: &str, prefix: &str| -> Vec<String> {
        context[key]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .map(|name| format!("{prefix}{name}"))
            .collect()
    };
    let mut refs = listed("branch_filters", "refs/heads/");
    refs.extend(listed("tag_filters", "refs/tags/"));
    refs
}

fn approved_context(context: &Value) -> Value {
    let event = &context["event"];
    if event == "pull_request" {
        return json!({
            "event": event,
            "refs": [],
            "pull_request": { "same_repository": {
                "base_branches": context["pull_request_base_branches"]
            } },
        });
    }
    json!({ "event": event, "refs": refs(context) })
}

fn approved_workflow(workflow: &Workflow) -> Result<Value, JobAuthorityError> {
    let mut value = serde_json::to_value(workflow)
        .map_err(|error| JobAuthorityError::Render(error.to_string()))?;
    if let Some(object) = value.as_object_mut() {
        object.insert("repository_id".to_owned(), json!(i64::MAX));
    }
    for job in value["jobs"].as_array_mut().into_iter().flatten() {
        let contexts: Vec<Value> = job["contexts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(approved_context)
            .collect();
        job["contexts"] = Value::Array(contexts);
    }
    Ok(value)
}

pub(super) fn within_limit(workflows: &[Workflow]) -> Result<(), JobAuthorityError> {
    let approved = workflows
        .iter()
        .map(approved_workflow)
        .collect::<Result<Vec<_>, _>>()?;
    let mut policy = Map::new();
    policy.insert("schema_version".to_owned(), json!(u32::MAX));
    policy.insert("connection_id".to_owned(), json!(text(CONNECTION_ID_BYTES)));
    policy.insert("binding_sha256".to_owned(), json!(text(SHA256_BYTES)));
    policy.insert("generation".to_owned(), json!(u64::MAX));
    policy.insert("policy_sha256".to_owned(), json!(text(SHA256_BYTES)));
    policy.insert(
        "generator".to_owned(),
        json!({
            "source_sha": text(SOURCE_SHA_BYTES),
            "artifact_sha256": text(SHA256_BYTES),
        }),
    );
    policy.insert("workflows".to_owned(), Value::Array(approved));
    let bytes = serde_json::to_vec(&Value::Object(policy))
        .map_err(|error| JobAuthorityError::Render(error.to_string()))?
        .len();
    within(
        JobAuthorityLimit::PolicyBytes,
        || "the policy velnor-host derives from the inventory".to_owned(),
        bytes,
    )
}
