// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

use crate::error::Reason;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawRunnerCost {
    second_job_seconds: Option<u64>,
}

pub(crate) fn second_job_seconds(raw: Option<RawRunnerCost>) -> Result<Option<u64>, Reason> {
    match raw.and_then(|cost| cost.second_job_seconds) {
        Some(0) => Err(Reason::InvalidValue {
            key: "runner_cost.second_job_seconds",
            value: "0".to_owned(),
        }),
        seconds => Ok(seconds),
    }
}
