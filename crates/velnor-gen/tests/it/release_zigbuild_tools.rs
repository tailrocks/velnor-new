// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release_fixture::{APP, INSTALL_STEP, executed, release_view, steps};
use crate::yaml_tree::{Node, parse};
use std::error::Error;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath, RepoView};
use velnor_rust::DetectError;

type TestResult = Result<(), Box<dyn Error>>;
const LEGACY_ARM: &str = concat!("ubuntu-", "24.04", "-arm");
const ZIG: &str = "zig = \"0.17.1\"\n";
const CARGO_ZIG: &str = "\"aqua:rust-cross/cargo-zigbuild\" = \"0.24.1\"\n";
const BOTH: &str =
    "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"linux-arm64\"]\n";

fn change(view: &mut RepoView, path: &str, from: &str, to: &str) -> TestResult {
    let path = RepoPath::new(path)?;
    let text = String::from_utf8(view.files.get(&path).ok_or("missing fixture")?.clone())?;
    assert!(text.contains(from), "fixture text missing");
    view.files
        .insert(path, text.replacen(from, to, 1).into_bytes());
    Ok(())
}

fn fixture(config: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut view = release_view(&[APP], Some(config))?;
    change(
        &mut view,
        "mise.toml",
        "[wrappers.cargo]\ncommand = \"mbx\"\nenv = { MBX_CARGO_SHIM_MODE = \"1\" }\n\n",
        "",
    )?;
    change(
        &mut view,
        "mise.toml",
        "rust = { version = \"1.99.1\", mr_boxington = true }\nmr-boxington = \"v1.30.0\"",
        "rust = \"1.99.1\"",
    )?;
    view.files.insert(
        RepoPath::new(".velnor/rust-ci.toml")?,
        b"full_run = \"off\"\n[cache]\nmbx = false\n".to_vec(),
    );
    crate::pipeline::pin_helper(&mut view, "0.1.109")?;
    Ok(view)
}

fn workflow(view: &RepoView) -> Result<Node, Box<dyn Error>> {
    let files = expected_files(view)?;
    Ok(parse(
        files.get(&RELEASE_WORKFLOW_PATH).ok_or("no workflow")?,
    )?)
}

pub(super) const RUST: &str = "'rust@1.99.1'";
pub(super) const RUST_ZIG: &str =
    "'rust@1.99.1' 'zig@0.17.1' 'aqua:rust-cross/cargo-zigbuild@0.24.1'";

fn build(tree: &Node, id: &str, command: &str, requests: &str) -> TestResult {
    let job = tree.at(&["jobs", id]).ok_or("missing job")?;
    let steps = steps(job);
    let binary = steps
        .iter()
        .position(|s| {
            s.get("uses")
                .and_then(Node::text)
                .is_some_and(|u| u.starts_with("jdx/mise-action@"))
        })
        .ok_or("missing mise")?;
    assert_eq!(
        steps[binary].at(&["with", "install"]).and_then(Node::text),
        Some("false")
    );
    assert_eq!(
        steps[binary]
            .at(&["with", "working_directory"])
            .and_then(Node::text),
        Some("${{ runner.temp }}")
    );
    let run_of = |s: &Node| s.get("run").and_then(Node::text).map(str::to_owned);
    let install = steps
        .iter()
        .position(|s| run_of(s) == Some(INSTALL_STEP.to_owned()))
        .ok_or("missing install")?;
    let compile = steps
        .iter()
        .position(|s| run_of(s).is_some_and(|r| r.starts_with(&executed(requests, command))))
        .ok_or("missing compile")?;
    assert!(binary < install && install < compile);
    Ok(())
}

#[test]
fn musl_installs_all_tools_before_zigbuild_on_both_runners() -> TestResult {
    let tree = workflow(&fixture(BOTH)?)?;
    for id in ["build-app-linux-x64", "build-app-linux-arm64"] {
        build(&tree, id, "cargo zigbuild ", RUST_ZIG)?;
    }
    Ok(())
}

#[test]
fn a_view_without_zig_is_refused_naming_zig() -> TestResult {
    let mut view = fixture(BOTH)?;
    change(&mut view, "mise.toml", ZIG, "")?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::ReleaseToolMissing { tool: "zig", .. })
    ));
    Ok(())
}

#[test]
fn a_view_without_cargo_zigbuild_is_refused() -> TestResult {
    let mut view = fixture(BOTH)?;
    change(&mut view, "mise.toml", CARGO_ZIG, "")?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "cargo-zigbuild",
            ..
        })
    ));
    Ok(())
}

#[test]
fn x64_only_zig_lock_is_refused_for_arm() -> TestResult {
    let mut view = fixture(BOTH)?;
    change(
        &mut view,
        "mise.lock",
        "[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://ziglang.org/download/0.17.1/zig-aarch64-linux-0.17.1.tar.xz\"\nchecksum = \"sha256:5555555555555555555555555555555555555555555555555555555555555555\"\n",
        "",
    )?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "zig",
            runner: LEGACY_ARM
        })
    ));
    let mut view = fixture(BOTH)?;
    change(
        &mut view,
        "mise.toml",
        ZIG,
        "zig = { version = \"0.17.1\", os = [\"linux/x64\"] }\n",
    )?;
    change(
        &mut view,
        "mise.lock",
        "[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://ziglang.org/download/0.17.1/zig-aarch64-linux-0.17.1.tar.xz\"\nchecksum = \"sha256:5555555555555555555555555555555555555555555555555555555555555555\"\n",
        "",
    )?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "zig",
            runner: LEGACY_ARM
        })
    ));
    Ok(())
}

#[test]
fn gnu_without_zig_pins_installs_rust_and_builds_natively() -> TestResult {
    let mut view = fixture(&format!("{BOTH}target = \"gnu\"\n"))?;
    change(&mut view, "mise.toml", ZIG, "")?;
    change(&mut view, "mise.toml", CARGO_ZIG, "")?;
    let tree = workflow(&view)?;
    for id in ["build-app-linux-x64", "build-app-linux-arm64"] {
        build(&tree, id, "cargo build ", RUST)?;
    }
    assert!(!format!("{tree:?}").contains("cargo zigbuild"));
    Ok(())
}

#[test]
fn unrelated_tool_requires_arm_lock_unless_restricted_to_x64() -> TestResult {
    let mut view = fixture(BOTH)?;
    change(
        &mut view,
        "mise.toml",
        ZIG,
        &format!("{ZIG}extra = \"1.0\"\n"),
    )?;
    change(
        &mut view,
        "mise.lock",
        "[[tools.zig]]",
        "[[tools.extra]]\nversion = \"1.0\"\n[tools.extra.\"platforms.linux-x64\"]\nurl = \"https://example.invalid/extra\"\nchecksum = \"sha256:abcd\"\n\n[[tools.zig]]",
    )?;
    assert!(
        matches!(expected_files(&view), Err(GenerateError::Detect(DetectError::ToolNotPrebuilt { ref tool, ref platform })) if tool == "extra" && platform == "linux-arm64")
    );
    change(
        &mut view,
        "mise.lock",
        "[[tools.zig]]",
        "[tools.extra.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/extra-arm\"\n\n[[tools.zig]]",
    )?;
    assert!(
        matches!(expected_files(&view), Err(GenerateError::Detect(DetectError::ToolNotPrebuilt { ref tool, ref platform })) if tool == "extra" && platform == "linux-arm64")
    );
    change(&mut view, "mise.lock", "url = \"https://example.invalid/extra-arm\"\n", "url = \"https://example.invalid/extra-arm\"\nchecksum = \"sha256:3e35e8f6913af92558ba09d7155f74e35dd1f0024ef3cd891637433ae4eacbdd\"\n")?;
    workflow(&view)?;
    change(
        &mut view,
        "mise.lock",
        "[tools.extra.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/extra-arm\"\nchecksum = \"sha256:3e35e8f6913af92558ba09d7155f74e35dd1f0024ef3cd891637433ae4eacbdd\"\n",
        "",
    )?;
    change(
        &mut view,
        "mise.toml",
        "extra = \"1.0\"",
        "extra = { version = \"1.0\", os = [\"linux/x64\"] }",
    )?;
    workflow(&view)?;
    Ok(())
}

const ZIG_ARM: &str = "[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://ziglang.org/download/0.17.1/zig-aarch64-linux-0.17.1.tar.xz\"\nchecksum = \"sha256:5555555555555555555555555555555555555555555555555555555555555555\"\n";
const EXTRA: &str = "additional_artifacts = [{ url = \"https://example.invalid/extra\" }]\n";

fn zig_arm_refused(view: &RepoView) -> bool {
    matches!(
        expected_files(view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "zig",
            runner: LEGACY_ARM
        })
    )
}

#[test]
fn a_defective_arm_lock_row_is_refused_until_repaired() -> TestResult {
    let defects = [
        (
            "no url",
            "[tools.zig.\"platforms.linux-arm64\"]\nchecksum = \"sha256:5555555555555555555555555555555555555555555555555555555555555555\"\n".to_owned(),
        ),
        (
            "no checksum",
            "[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://ziglang.org/download/0.17.1/zig-aarch64-linux-0.17.1.tar.xz\"\n"
                .to_owned(),
        ),
        (
            "malformed checksum",
            ZIG_ARM.replace("sha256:5555555555555555555555555555555555555555555555555555555555555555", "invalid"),
        ),
        ("unchecked additional artifact", format!("{ZIG_ARM}{EXTRA}")),
    ];
    for (name, defect) in defects {
        let mut view = fixture(BOTH)?;
        change(&mut view, "mise.lock", ZIG_ARM, &defect)?;
        assert!(zig_arm_refused(&view), "{name} was accepted");
        change(&mut view, "mise.lock", &defect, ZIG_ARM)?;
        workflow(&view)?;
    }
    let mut view = fixture(BOTH)?;
    let checked = EXTRA.replace('}', ", checksum = \"sha256:abcd\" }");
    change(&mut view, "mise.lock", ZIG_ARM, &format!("{ZIG_ARM}{checked}"))?;
    workflow(&view)?;
    Ok(())
}

#[test]
fn a_disabled_lockfile_is_refused_until_the_setting_is_removed() -> TestResult {
    let mut view = fixture(BOTH)?;
    change(
        &mut view,
        "mise.toml",
        "[tools]",
        "[settings]\nlockfile = false\n\n[tools]",
    )?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::ReleaseLockfileDisabled { ref path }) if path.as_str() == "mise.toml"
    ));
    change(
        &mut view,
        "mise.toml",
        "[settings]\nlockfile = false\n\n",
        "",
    )?;
    workflow(&view)?;
    Ok(())
}

const ZIG_ROWS: &str = "[tools.zig.\"platforms.linux-x64\"]\nurl = \"https://ziglang.org/download/0.16.0/zig-x86_64-linux-0.16.0.tar.xz\"\nchecksum = \"sha256:4444444444444444444444444444444444444444444444444444444444444444\"\n\n[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://ziglang.org/download/0.16.0/zig-aarch64-linux-0.16.0.tar.xz\"\nchecksum = \"sha256:5555555555555555555555555555555555555555555555555555555555555555\"\n\n";

const MACOS: &str = "[[binaries]]\npackage = \"app\"\nplatforms = [\"macos-arm64\"]\n";

fn macos_fixture(config: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut view = fixture(config)?;
    crate::pipeline::pin_helper(&mut view, &crate::release_fixture::macho_pin())?;
    Ok(view)
}

fn zig_row(platform: &str) -> String {
    let (arch, digit) = if platform == "linux-x64" {
        ("x86_64", "4")
    } else {
        ("aarch64", "5")
    };
    format!(
        "[tools.zig.\"platforms.{platform}\"]\nurl = \"https://ziglang.org/download/0.17.1/zig-{arch}-linux-0.17.1.tar.xz\"\nchecksum = \"sha256:{}\"\n",
        digit.repeat(64)
    )
}

#[test]
fn a_macos_target_built_on_ubuntu_needs_the_x64_zig_row() -> TestResult {
    let mut view = macos_fixture(MACOS)?;
    change(&mut view, "mise.lock", &zig_row("linux-x64"), "")?;
    assert!(
        matches!(expected_files(&view), Err(GenerateError::Detect(DetectError::ToolNotPrebuilt { ref tool, ref platform })) if tool == "zig" && platform == "linux-x64")
    );
    let mut view = macos_fixture(MACOS)?;
    change(&mut view, "mise.lock", &zig_row("linux-arm64"), "")?;
    let tree = workflow(&view)?;
    build(&tree, "build-app-macos-arm64", "cargo zigbuild ", RUST_ZIG)?;
    Ok(())
}

#[test]
fn a_native_macos_entry_with_a_gnu_linux_platform_needs_no_zig_pins() -> TestResult {
    let mut view = macos_fixture(
        "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"macos-arm64\"]\ntarget = \"gnu\"\nmacos_runner = true\n",
    )?;
    change(&mut view, "mise.toml", ZIG, "")?;
    change(&mut view, "mise.toml", CARGO_ZIG, "")?;
    let tree = workflow(&view)?;
    build(&tree, "build-app-macos-arm64", "cargo build ", RUST)?;
    build(&tree, "build-app-linux-x64", "cargo build ", RUST)?;
    assert!(!format!("{tree:?}").contains("cargo zigbuild"));
    Ok(())
}

fn two_zig_versions(older_lock_version: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut view = fixture(BOTH)?;
    change(
        &mut view,
        "mise.toml",
        ZIG,
        "zig = [\"0.16.0\", \"0.17.1\"]\n",
    )?;
    change(
        &mut view,
        "mise.lock",
        "[[tools.zig]]",
        &format!("[[tools.zig]]\nversion = \"{older_lock_version}\"\n\n{ZIG_ROWS}[[tools.zig]]"),
    )?;
    Ok(view)
}

#[test]
fn two_exact_requests_each_match_their_own_locked_row() -> TestResult {
    workflow(&two_zig_versions("0.16.0")?)?;
    Ok(())
}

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

#[test]
fn a_locked_row_equal_to_none_of_the_exact_requests_is_refused() -> TestResult {
    assert!(matches!(
        expected_files(&two_zig_versions("0.16.0.5")?),
        Err(GenerateError::ReleaseToolMissing { tool: "zig", .. })
    ));
    Ok(())
}

mod exact;
mod selected;
mod top_level;
