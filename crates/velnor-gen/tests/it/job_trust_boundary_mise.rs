// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

pub(crate) fn is_mise_action(step: &Value) -> bool {
    let _ = step;
    false
}

pub(crate) fn mise_reads_repository_config(step: &Value) -> bool {
    let _ = step;
    false
}
