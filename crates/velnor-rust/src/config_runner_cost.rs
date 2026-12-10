// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawRunnerCost {
    second_job_seconds: Option<u64>,
}

pub(crate) fn second_job_seconds(raw: Option<RawRunnerCost>) -> Option<u64> {
    raw.and_then(|cost| cost.second_job_seconds)
}
