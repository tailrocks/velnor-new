// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::PrivateSources;

use crate::release_steps::permissions;

pub(crate) fn build_permissions(private: Option<&PrivateSources>) -> Vec<(String, String)> {
    let handoff = private.is_some_and(|sources| sources.handoff().is_some());
    let scopes: &[(&str, &str)] = if handoff {
        &[("actions", "read"), ("contents", "read")]
    } else {
        &[("contents", "read")]
    };
    permissions(scopes)
}
