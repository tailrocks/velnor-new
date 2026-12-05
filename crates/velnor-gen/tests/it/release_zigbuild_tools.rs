// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release_fixture::{APP, release_view, steps};
use crate::yaml_tree::{Node, parse};
use std::error::Error;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath, RepoView};
use velnor_rust::DetectError;

type TestResult = Result<(), Box<dyn Error>>;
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

fn build(tree: &Node, id: &str, command: &str, args: Option<&str>) -> TestResult {
    let job = tree.at(&["jobs", id]).ok_or("missing job")?;
    let steps = steps(job);
    let install = steps
        .iter()
        .position(|s| {
            s.get("name")
                .and_then(Node::text)
                .is_some_and(|n| n.starts_with("Install "))
                && s.get("uses")
                    .and_then(Node::text)
                    .is_some_and(|u| u.starts_with("jdx/mise-action@"))
        })
        .ok_or("missing install")?;
    let compile = steps
        .iter()
        .position(|s| {
            s.get("run")
                .and_then(Node::text)
                .is_some_and(|r| r.starts_with(command))
        })
        .ok_or("missing compile")?;
    assert!(install < compile);
    assert_eq!(
        steps[install]
            .at(&["with", "install_args"])
            .and_then(Node::text),
        args
    );
    Ok(())
}

#[test]
fn musl_installs_all_tools_before_zigbuild_on_both_runners() -> TestResult {
    let tree = workflow(&fixture(BOTH)?)?;
    for id in ["build-app-linux-x64", "build-app-linux-arm64"] {
        build(&tree, id, "cargo zigbuild ", None)?;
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
        "[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n",
        "",
    )?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "zig",
            runner: "ubuntu-24.04-arm"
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
        "[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n",
        "",
    )?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "zig",
            runner: "ubuntu-24.04-arm"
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
        build(&tree, id, "cargo build ", Some("rust"))?;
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

const ZIG_ARM: &str = "[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n";
const EXTRA: &str = "additional_artifacts = [{ url = \"https://example.invalid/extra\" }]\n";

fn zig_arm_refused(view: &RepoView) -> bool {
    matches!(
        expected_files(view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "zig",
            runner: "ubuntu-24.04-arm"
        })
    )
}

#[test]
fn a_defective_arm_lock_row_is_refused_until_repaired() -> TestResult {
    let defects = [
        (
            "no url",
            "[tools.zig.\"platforms.linux-arm64\"]\nchecksum = \"sha256:abcd\"\n".to_owned(),
        ),
        (
            "no checksum",
            "[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/tool\"\n"
                .to_owned(),
        ),
        (
            "malformed checksum",
            ZIG_ARM.replace("sha256:abcd", "invalid"),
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

const ZIG_ROWS: &str = "[tools.zig.\"platforms.linux-x64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n\n[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n\n";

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
fn a_locked_row_equal_to_none_of_the_exact_requests_is_refused() -> TestResult {
    assert!(matches!(
        expected_files(&two_zig_versions("0.16.0.5")?),
        Err(GenerateError::ReleaseToolMissing { tool: "zig", .. })
    ));
    Ok(())
}

type Case = (&'static str, &'static str, &'static str, Option<(&'static str, String)>);

#[test]
fn every_request_of_a_release_tool_must_be_an_exact_version() -> TestResult {
    let zig_row = "[[tools.zig]]\nversion = \"0.17.1\"";
    let cargo_row = "[[tools.\"aqua:rust-cross/cargo-zigbuild\"]]\nversion = \"0.24.1\"";
    let cases: [Case; 6] = [
        ("zig", ZIG, "zig = \"0.17\"\n", None),
        ("zig", ZIG, "zig = \"latest\"\n", None),
        (
            "zig",
            ZIG,
            "zig = [\"0.17.1\", \"latest\"]\n",
            Some((
                zig_row,
                format!("{zig_row}\nspecifiers = [\"0.17.1\", \"latest\"]"),
            )),
        ),
        (
            "zig",
            ZIG,
            "zig = [\"0.16.0\", \"latest\"]\n",
            Some((
                zig_row,
                format!(
                    "[[tools.zig]]\nversion = \"0.16.0\"\nspecifiers = [\"0.16.0\"]\n\n{ZIG_ROWS}{zig_row}\nspecifiers = [\"latest\"]"
                ),
            )),
        ),
        (
            "cargo-zigbuild",
            CARGO_ZIG,
            "\"aqua:rust-cross/cargo-zigbuild\" = \"0.24\"\n",
            None,
        ),
        (
            "cargo-zigbuild",
            CARGO_ZIG,
            "\"aqua:rust-cross/cargo-zigbuild\" = [\"0.24.1\", \"latest\"]\n",
            Some((
                cargo_row,
                format!("{cargo_row}\nspecifiers = [\"0.24.1\", \"latest\"]"),
            )),
        ),
    ];
    let mut accepted = Vec::new();
    for (tool, from, to, lock) in cases {
        let mut view = fixture(BOTH)?;
        change(&mut view, "mise.toml", from, to)?;
        if let Some((lock_from, lock_to)) = lock {
            change(&mut view, "mise.lock", lock_from, &lock_to)?;
        }
        match expected_files(&view) {
            Err(GenerateError::ReleaseToolVersionNotExact { tool: refused, .. })
                if refused == tool => {}
            other => accepted.push(format!("{tool} {to}: {:?}", other.err())),
        }
    }
    assert!(accepted.is_empty(), "{accepted:?}");
    Ok(())
}

fn rekey_lock(view: &mut RepoView, from: &str, to: &str) -> TestResult {
    let lock = RepoPath::new("mise.lock")?;
    let text = String::from_utf8(view.files.get(&lock).ok_or("no mise.lock")?.clone())?;
    view.files.insert(lock, text.replace(from, to).into_bytes());
    Ok(())
}

fn append_lock_rows(view: &mut RepoView, key: &str, version: &str) -> TestResult {
    let lock = RepoPath::new("mise.lock")?;
    let mut text = String::from_utf8(view.files.get(&lock).ok_or("no mise.lock")?.clone())?;
    text.push_str(&format!(
        "\n[[tools.\"{key}\"]]\nversion = \"{version}\"\n\n[tools.\"{key}\".\"platforms.linux-x64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n\n[tools.\"{key}\".\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n"
    ));
    view.files.insert(lock, text.into_bytes());
    Ok(())
}

#[test]
fn a_top_level_key_that_only_ends_in_the_tool_name_is_not_the_tool() -> TestResult {
    let cases = [
        (
            "zig",
            ZIG,
            "\"github:acme/zig\" = \"0.17.1\"\n",
            "tools.zig",
            "tools.\"github:acme/zig\"",
        ),
        (
            "cargo-zigbuild",
            CARGO_ZIG,
            "\"github:acme/cargo-zigbuild\" = \"0.24.1\"\n",
            "tools.\"aqua:rust-cross/cargo-zigbuild\"",
            "tools.\"github:acme/cargo-zigbuild\"",
        ),
    ];
    let mut accepted = Vec::new();
    for (tool, from, to, lock_from, lock_to) in cases {
        let mut view = fixture(BOTH)?;
        change(&mut view, "mise.toml", from, to)?;
        rekey_lock(&mut view, lock_from, lock_to)?;
        match expected_files(&view) {
            Err(GenerateError::ReleaseToolKeyNotAccepted { tool: refused, .. })
                if refused == tool => {}
            other => accepted.push(format!("{tool}: {:?}", other.err())),
        }
    }
    assert!(accepted.is_empty(), "{accepted:?}");
    Ok(())
}

#[test]
fn two_top_level_keys_naming_one_tool_are_refused() -> TestResult {
    let cases = [
        ("zig", ZIG, "core:zig", "0.17.1"),
        (
            "cargo-zigbuild",
            CARGO_ZIG,
            "github:acme/cargo-zigbuild",
            "0.24.1",
        ),
    ];
    let mut accepted = Vec::new();
    for (tool, base, key, version) in cases {
        let mut view = fixture(BOTH)?;
        change(
            &mut view,
            "mise.toml",
            base,
            &format!("{base}\"{key}\" = \"{version}\"\n"),
        )?;
        append_lock_rows(&mut view, key, version)?;
        match expected_files(&view) {
            Err(GenerateError::ReleaseToolRepeated { tool: refused, .. }) if refused == tool => {}
            other => accepted.push(format!("{tool}: {:?}", other.err())),
        }
    }
    assert!(accepted.is_empty(), "{accepted:?}");
    Ok(())
}

mod selected;
