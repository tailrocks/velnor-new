// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod io_builder_run;

use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::{Command, Output};

const NAMESPACE: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../scripts/archive-guard-build-namespace.sh"
);
const POLICY: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../.velnor/version-policy.toml"
);
const TOOLCHAIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/../../rust-toolchain.toml");

fn call(function: &str, args: &[&str]) -> Result<Output, Box<dyn Error>> {
    Ok(Command::new("bash")
        .args([
            "-c",
            "source \"$1\"; shift; \"$@\"",
            "bash",
            NAMESPACE,
            function,
        ])
        .args(args)
        .output()?)
}

fn read_pin(policy: &Path) -> Result<Output, Box<dyn Error>> {
    let policy = policy.to_str().ok_or("the policy path is not UTF-8")?;
    call("archive_guard_policy_tool", &[policy, "rust"])
}

fn pin_of(body: &str) -> Result<Output, Box<dyn Error>> {
    let temp = tempfile::tempdir()?;
    let policy = temp.path().join("policy.toml");
    fs::write(&policy, body)?;
    read_pin(&policy)
}

#[test]
fn the_reader_returns_the_rust_pin_of_the_tools_table() -> Result<(), Box<dyn Error>> {
    let output = pin_of(
        "[tools]\nrust = \"9.8.7\"\nmr-boxington = \"1.2.3\"\n\n[other]\nrust = \"1.0.0\"\n",
    )?;
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout)?, "9.8.7\n");
    Ok(())
}

#[test]
fn the_reader_refuses_a_policy_without_exactly_one_rust_pin_in_tools() -> Result<(), Box<dyn Error>>
{
    for body in [
        "[other]\nrust = \"1.0.0\"\n\n[tools]\nmr-boxington = \"1.2.3\"\n",
        "[tools]\nrust = \"9.8.7\"\nrust = \"9.8.6\"\n",
        "[tools]\nmr-boxington = \"1.2.3\"\n",
    ] {
        assert!(!pin_of(body)?.status.success(), "{body}");
    }
    Ok(())
}

#[test]
fn the_repository_policy_pins_the_rust_of_the_toolchain_file() -> Result<(), Box<dyn Error>> {
    let output = read_pin(Path::new(POLICY))?;
    assert!(output.status.success());
    let pinned = String::from_utf8(output.stdout)?;
    let toolchain = fs::read_to_string(TOOLCHAIN)?;
    let channel = toolchain
        .lines()
        .find_map(|line| line.strip_prefix("channel = \""))
        .and_then(|rest| rest.strip_suffix('"'))
        .ok_or("rust-toolchain.toml has no channel")?;
    assert_eq!(pinned.trim_end(), channel);
    Ok(())
}

#[test]
fn the_compiler_check_accepts_only_the_exact_tool_and_version() -> Result<(), Box<dyn Error>> {
    let wanted = "9.8.7";
    for (tool, line, accepted) in [
        (
            "rustc",
            format!("rustc {wanted} (0123456789ab 2026-01-01)"),
            true,
        ),
        (
            "rustc",
            "rustc 9.8.6 (0123456789ab 2026-01-01)".to_owned(),
            false,
        ),
        (
            "rustc",
            "rustc 9.8.70 (0123456789ab 2026-01-01)".to_owned(),
            false,
        ),
        (
            "rustc",
            format!("cargo {wanted} (0123456789ab 2026-01-01)"),
            false,
        ),
    ] {
        let output = call("archive_guard_compiler_is", &[tool, wanted, &line])?;
        assert_eq!(output.status.success(), accepted, "{line}");
    }
    Ok(())
}
