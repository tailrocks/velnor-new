// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

const DEFAULT_SHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

pub(super) fn default_context() -> Value {
    let text = |value: &str| json!({"t": 0, "s": value});
    json!({"github": {"t": 2, "d": [
        {"k": "repository", "v": text("tailrocks/velnor-new")},
        {"k": "repository_id", "v": text("1")},
        {"k": "event_name", "v": text("push")},
        {"k": "sha", "v": text(DEFAULT_SHA)},
        {"k": "ref", "v": text("refs/heads/main")},
        {"k": "server_url", "v": text("https://github.com")},
        {"k": "run_id", "v": text("11")},
        {"k": "run_attempt", "v": text("1")},
    ]}})
}
