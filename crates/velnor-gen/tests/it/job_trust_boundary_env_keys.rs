// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::sync::LazyLock;

use serde_json::Value;

pub(crate) const ENV_PAIRS_PATH: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/job_trust_boundary_env_pairs.json");

pub(crate) type EnvPairs = BTreeSet<(String, String, String)>;

static ALLOWED: LazyLock<EnvPairs> = LazyLock::new(|| {
    serde_json::from_str(include_str!("job_trust_boundary_env_pairs.json")).unwrap_or_default()
});

pub(crate) fn allowed_pairs() -> &'static EnvPairs {
    &ALLOWED
}

fn level_is_generated(level: &str, env: &Value) -> bool {
    match env {
        Value::Null => true,
        Value::Object(map) => map.iter().all(|(name, value)| {
            value
                .as_str()
                .is_some_and(|value| ALLOWED.contains(&(level.to_owned(), name.clone(), value.to_owned())))
        }),
        _ => false,
    }
}

pub(crate) fn env_is_generated(step: &Value, job: &Value, workflow: &Value) -> bool {
    [("step", step), ("job", job), ("workflow", workflow)]
        .into_iter()
        .all(|(level, value)| level_is_generated(level, &value["env"]))
}
