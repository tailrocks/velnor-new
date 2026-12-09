// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

pub(crate) const VIEW_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/job_trust_views");

pub(crate) fn view_name(id: &str) -> String {
    format!("{}.json", id.replace('/', "--"))
}

pub(crate) fn trust_view(_workflow: &Value) -> Value {
    Value::Null
}

pub(crate) fn view_matches(_id: &str, _workflow: &Value) -> bool {
    true
}
