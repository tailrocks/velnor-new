// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{NESTED_TARGET, absolute, audit_recorded, prepared, record_test_run};

use super::super::unit;

#[test]
fn a_nested_build_script_with_its_regular_output_is_accepted() {
    let repo = prepared();
    unit(&repo, "elsewhere/build.rs", "fn main() {}\n");
    unit(
        &repo,
        &format!(
            "{NESTED_TARGET}/debug/build/lib/f00000000000000b/out/build_script_build-f00000000000000b.d"
        ),
        &format!("x.d: {}\n", absolute(&repo, "elsewhere/build.rs")),
    );
    unit(
        &repo,
        &format!("{NESTED_TARGET}/debug/build/lib/f00000000000000a/run/stdout"),
        "cargo:rerun-if-env-changed=X\n",
    );
    record_test_run(&repo);

    let output = audit_recorded(&repo);
    assert!(output.status.success(), "{output:?}");
}
