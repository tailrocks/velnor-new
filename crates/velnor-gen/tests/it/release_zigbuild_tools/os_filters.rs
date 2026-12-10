// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{BOTH, RUST_ZIG, TestResult, ZIG, build, change, fixture, workflow};

#[test]
fn a_platform_filtered_table_request_is_installed_on_its_own_runner_only() -> TestResult {
    let mut view = fixture(BOTH)?;
    change(
        &mut view,
        "mise.toml",
        ZIG,
        "zig = [{ version = \"0.17.1\", os = [\"linux/x64\"] }, { version = \"0.17.1\", os = [\"linux/arm64\"] }]\n",
    )?;
    let tree = workflow(&view)?;
    for id in ["build-app-linux-x64", "build-app-linux-arm64"] {
        build(&tree, id, "cargo zigbuild ", RUST_ZIG)?;
    }
    Ok(())
}

#[test]
fn a_string_form_os_filter_names_its_runners_like_the_array_form() -> TestResult {
    let mut view = fixture(BOTH)?;
    change(
        &mut view,
        "mise.toml",
        ZIG,
        "zig = { version = \"0.17.1\", os = \"linux\" }\n",
    )?;
    let tree = workflow(&view)?;
    for id in ["build-app-linux-x64", "build-app-linux-arm64"] {
        build(&tree, id, "cargo zigbuild ", RUST_ZIG)?;
    }
    Ok(())
}
