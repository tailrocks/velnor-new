// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn changing_a_path_module_payload_selects_its_original_member() {
    let planned = plan_after_changing("path-module-payload", "crates/path-payload/src/payload.txt");
    assert!(!planned.skips("path-owner"), "{}", planned.stderr);
    assert!(!planned.skips("path-payload"), "{}", planned.stderr);
    assert!(planned.skips("leaf"), "{}", planned.stderr);
    assert!(planned.stderr.is_empty(), "{}", planned.stderr);
}
