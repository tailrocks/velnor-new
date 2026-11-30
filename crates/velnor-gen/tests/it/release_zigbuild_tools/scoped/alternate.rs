// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use velnor_gen::GenerateError;
use velnor_model::RepoView;

use super::{TestResult, ZIG_LOCK, assert_scoped_arm_build, change, planned_files, scoped_fixture};

fn alias_lock(tool: &str, version: &str) -> String {
    format!(
        concat!(
            "[[tools.{tool:?}]]\nversion = {version:?}\n\n",
            "[tools.{tool:?}.\"platforms.linux-x64\"]\nurl = \"https://example.invalid/alias-x64\"\nchecksum = \"sha256:abcd\"\n\n",
            "[tools.{tool:?}.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/alias-arm64\"\nchecksum = \"sha256:abcd\"\n\n",
        ),
        tool = tool,
        version = version,
    )
}

fn view_with_alias(configured: &str, lock: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut view = scoped_fixture()?;
    change(
        &mut view,
        "mise.toml",
        "[tools]\n",
        &format!("[tools]\n{configured}"),
    )?;
    change(
        &mut view,
        "mise.lock",
        ZIG_LOCK,
        &format!("{lock}{ZIG_LOCK}"),
    )?;
    Ok(view)
}

#[test]
fn scoped_musl_checks_platform_support_for_the_core_zig_alias() -> TestResult {
    let lock = alias_lock("core:zig", "0.88.6");
    let mut view = view_with_alias(
        "\"core:zig\" = { version = \"0.88.6\", os = [\"linux/x64\"] }\n",
        &lock,
    )?;
    assert!(matches!(
        planned_files(&view),
        Err(GenerateError::ReleaseTaskToolExcluded {
            tool: "zig",
            runner: "ubuntu-24.04-arm"
        })
    ));
    change(&mut view, "mise.toml", "linux/x64", "linux")?;
    assert_scoped_arm_build(&view)
}

#[test]
fn scoped_musl_refuses_inline_backend_options() -> TestResult {
    let tool = "aqua:rust-cross/cargo-zigbuild[libc=gnu]";
    let lock = alias_lock(tool, "0.57.8");
    let configured = format!("{tool:?} = \"0.57.8\"\n");
    let mut view = view_with_alias(&configured, &lock)?;
    assert!(matches!(
        planned_files(&view),
        Err(GenerateError::ReleaseTaskToolHasOptions {
            tool: "aqua:rust-cross/cargo-zigbuild",
            runner: "ubuntu-24.04"
        })
    ));
    change(&mut view, "mise.toml", &configured, "")?;
    change(&mut view, "mise.lock", &lock, "")?;
    assert_scoped_arm_build(&view)
}
