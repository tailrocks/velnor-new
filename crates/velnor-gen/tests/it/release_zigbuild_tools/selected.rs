// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    ARM_UBUNTU_2604, BOTH, CARGO_ZIG, RUST, RUST_ZIG, TestResult, ZIG, ZIG_ARM, ZIG_ROWS,
    ZIGBUILD_TOOLS_HELPER, build, change, fixture, workflow, zig_arm_refused,
};
use crate::release_fixture::{INSTALL_STEP, executed};
use crate::tool_lock_edit::{append_lock_rows, rekey_lock};
use crate::release_fixture::steps;
use crate::yaml_tree::Node;
use std::error::Error;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, RepoView};
use velnor_release::{ReleaseError, ZigbuildToolsError};

const TASK: &str = "\n[tasks.zigbuild-tools]\ntools = { zig = \"0.17.1\", \"aqua:rust-cross/cargo-zigbuild\" = \"0.24.1\" }\nrun = \"true\"\n";

fn selected(config: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut view = fixture(&format!(
        "zigbuild_tools_task = \"zigbuild-tools\"\n{config}"
    ))?;
    crate::pipeline::pin_helper(&mut view, ZIGBUILD_TOOLS_HELPER)?;
    change(&mut view, "mise.toml", ZIG, "")?;
    change(&mut view, "mise.toml", CARGO_ZIG, "")?;
    let mise = RepoPath::new("mise.toml")?;
    let mut text = String::from_utf8(view.files.get(&mise).ok_or("no mise.toml")?.clone())?;
    text.push_str(TASK);
    view.files.insert(mise, text.into_bytes());
    Ok(view)
}

type NamedStep = (String, Option<String>);

fn named_steps(tree: &Node, id: &str) -> Result<Vec<NamedStep>, Box<dyn Error>> {
    let job = tree.at(&["jobs", id]).ok_or("missing job")?;
    Ok(steps(job)
        .iter()
        .map(|step| {
            (
                step.get("name")
                    .and_then(Node::text)
                    .unwrap_or_default()
                    .to_owned(),
                step.get("run").and_then(Node::text).map(str::to_owned),
            )
        })
        .collect())
}

#[test]
fn a_selected_task_installs_its_two_tools_and_activates_them_for_the_zigbuild_compile() -> TestResult {
    let view = selected(BOTH)?;
    let mise = String::from_utf8(
        view.files
            .get(&RepoPath::new("mise.toml")?)
            .ok_or("no mise.toml")?
            .clone(),
    )?;
    assert!(!mise.contains("[tools]\nzig"));
    let tree = workflow(&view)?;
    for id in ["build-app-linux-x64", "build-app-linux-arm64"] {
        let found = named_steps(&tree, id)?;
        let at = |name: &str| {
            found
                .iter()
                .position(|(step, _)| step == name)
                .ok_or(format!("{id} has no step {name}"))
        };
        let setup = at("Install mise")?;
        let install = at("Install the build tools")?;
        assert_eq!(found[install].1, Some(INSTALL_STEP.to_owned()));
        let compile = found
            .iter()
            .position(|(_, run)| {
                run.as_deref()
                    .is_some_and(|run| run.starts_with(&executed(RUST_ZIG, "cargo zigbuild ")))
            })
            .ok_or("no zigbuild compile")?;
        assert!(setup < install && install < compile);
    }
    Ok(())
}

#[test]
fn a_selected_task_does_not_change_a_gnu_build() -> TestResult {
    let tree = workflow(&selected(&format!("{BOTH}target = \"gnu\"\n"))?)?;
    for id in ["build-app-linux-x64", "build-app-linux-arm64"] {
        assert!(
            named_steps(&tree, id)?
                .iter()
                .all(|(step, _)| !step.contains("zigbuild tools"))
        );
        build(&tree, id, "cargo build ", RUST)?;
    }
    Ok(())
}

#[test]
fn selected_tools_need_their_exact_version_locked_with_a_checksum_on_each_runner() -> TestResult {
    let mut view = selected(BOTH)?;
    change(&mut view, "mise.lock", ZIG_ARM, "")?;
    assert!(zig_arm_refused(&view, ARM_UBUNTU_2604));
    let mut view = selected(BOTH)?;
    change(&mut view, "mise.toml", "zig = \"0.17.1\"", "zig = \"0.17.2\"")?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::ReleaseToolMissing { tool: "zig", .. })
    ));
    Ok(())
}

#[test]
fn a_selection_needs_a_defined_task_and_exact_versions() -> TestResult {
    let mut view = selected(BOTH)?;
    change(
        &mut view,
        "mise.toml",
        "[tasks.zigbuild-tools]",
        "[tasks.other]",
    )?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Release(ReleaseError::Zigbuild(
            ZigbuildToolsError::TaskMissing { .. }
        )))
    ));
    let mut view = selected(BOTH)?;
    change(&mut view, "mise.toml", "zig = \"0.17.1\"", "zig = \"0.17\"")?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Release(ReleaseError::Zigbuild(
            ZigbuildToolsError::VersionNotExact { tool: "zig", .. }
        )))
    ));
    let mut view = selected(BOTH)?;
    change(
        &mut view,
        "mise.toml",
        ", \"aqua:rust-cross/cargo-zigbuild\" = \"0.24.1\" }\nrun",
        " }\nrun",
    )?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Release(ReleaseError::Zigbuild(
            ZigbuildToolsError::ToolMissing {
                tool: "cargo-zigbuild",
                ..
            }
        )))
    ));
    Ok(())
}

#[test]
fn an_exact_request_needs_a_lock_row_of_exactly_that_version() -> TestResult {
    let row = "[[tools.zig]]\nversion = \"0.17.1\"";
    let other = "[[tools.zig]]\nversion = \"0.17.1.5\"";
    let mut selected_view = selected(BOTH)?;
    change(&mut selected_view, "mise.lock", row, other)?;
    assert!(matches!(
        expected_files(&selected_view),
        Err(GenerateError::ReleaseToolMissing { tool: "zig", .. })
    ));
    let mut top_level = fixture(BOTH)?;
    change(&mut top_level, "mise.lock", row, other)?;
    assert!(matches!(
        expected_files(&top_level),
        Err(GenerateError::ReleaseToolMissing { tool: "zig", .. })
    ));
    Ok(())
}

#[test]
fn images_and_a_zigbuild_tools_task_cannot_be_combined() -> TestResult {
    let mut view = selected(BOTH)?;
    crate::pipeline::pin_helper(&mut view, ZIGBUILD_TOOLS_HELPER)?;
    let config = RepoPath::new(".velnor/rust-ci.toml")?;
    let mut text = String::from_utf8(view.files.get(&config).ok_or("no rust-ci.toml")?.clone())?;
    text.push_str("\n[[image]]\nname = \"app\"\nbins = [\"app\"]\n\n[[image.registry]]\nhost = \"docker.io\"\nrepository = \"acme/app\"\nusername = \"secrets.U\"\ntoken = \"secrets.T\"\n");
    view.files.insert(config, text.into_bytes());
    let error = expected_files(&view)
        .err()
        .ok_or("the combination was accepted")?;
    assert!(
        matches!(error, GenerateError::ZigbuildTaskWithImages),
        "{error}"
    );
    Ok(())
}

#[test]
fn top_level_pins_do_not_let_a_zigbuild_tools_task_share_a_repository_with_images() -> TestResult {
    let mut view = fixture(&format!(
        "zigbuild_tools_task = \"zigbuild-tools\"\n{BOTH}"
    ))?;
    crate::pipeline::pin_helper(&mut view, ZIGBUILD_TOOLS_HELPER)?;
    let mise = RepoPath::new("mise.toml")?;
    let mut text = String::from_utf8(view.files.get(&mise).ok_or("no mise.toml")?.clone())?;
    assert!(text.contains(ZIG) && text.contains(CARGO_ZIG));
    text.push_str(TASK);
    view.files.insert(mise, text.into_bytes());
    let config = RepoPath::new(".velnor/rust-ci.toml")?;
    let mut text = String::from_utf8(view.files.get(&config).ok_or("no rust-ci.toml")?.clone())?;
    text.push_str("\n[[image]]\nname = \"app\"\nbins = [\"app\"]\n\n[[image.registry]]\nhost = \"docker.io\"\nrepository = \"acme/app\"\nusername = \"secrets.U\"\ntoken = \"secrets.T\"\n");
    view.files.insert(config, text.into_bytes());
    let error = expected_files(&view)
        .err()
        .ok_or("the combination was accepted")?;
    assert!(matches!(error, GenerateError::ZigbuildTaskWithImages), "{error}");
    Ok(())
}

fn with_dot_mise(view: &mut RepoView, text: &str) -> TestResult {
    view.files
        .insert(RepoPath::new(".mise.toml")?, text.as_bytes().to_vec());
    Ok(())
}

fn install_step(view: &RepoView, id: &str) -> Result<Option<String>, Box<dyn Error>> {
    Ok(named_steps(&workflow(view)?, id)?
        .into_iter()
        .find(|(step, _)| step == "Install the build tools")
        .and_then(|(_, run)| run))
}

#[test]
fn a_lone_core_zig_key_is_the_zig_of_a_task() -> TestResult {
    let mut view = selected(BOTH)?;
    change(
        &mut view,
        "mise.toml",
        "zig = \"0.17.1\"",
        "\"core:zig\" = \"0.17.1\"",
    )?;
    rekey_lock(&mut view, "tools.zig", "tools.\"core:zig\"")?;
    workflow(&view)?;
    Ok(())
}

#[test]
fn a_stale_locked_row_beside_the_selected_version_is_accepted() -> TestResult {
    let mut view = selected(BOTH)?;
    change(
        &mut view,
        "mise.lock",
        "[[tools.zig]]",
        &format!("[[tools.zig]]\nversion = \"0.16.0\"\n\n{ZIG_ROWS}[[tools.zig]]"),
    )?;
    workflow(&view)?;
    Ok(())
}

#[test]
fn a_task_defined_in_two_mise_configs_is_refused() -> TestResult {
    for second in [
        "[tasks.zigbuild-tools]\ntools = { zig = \"0.17.1\" }\nrun = \"true\"\n",
        "[tasks.zigbuild-tools]\ntools = { zig = \"0.17.1\" }\n",
    ] {
        let mut view = selected(BOTH)?;
        with_dot_mise(&mut view, second)?;
        assert!(
            matches!(
                expected_files(&view),
                Err(GenerateError::Release(ReleaseError::Zigbuild(
                    ZigbuildToolsError::TaskDefinedTwice { .. }
                )))
            ),
            "{second}"
        );
    }
    Ok(())
}

#[test]
fn a_task_defined_in_the_second_mise_config_alone_is_used() -> TestResult {
    let mut view = selected(BOTH)?;
    change(&mut view, "mise.toml", TASK, "")?;
    with_dot_mise(&mut view, TASK)?;
    assert_eq!(
        install_step(&view, "build-app-linux-x64")?.as_deref(),
        Some(INSTALL_STEP)
    );
    Ok(())
}

#[test]
fn a_backend_key_that_only_ends_in_the_tool_name_is_not_the_tool() -> TestResult {
    let cases = [
        (
            "zig",
            "zig = \"0.17.1\"",
            "\"github:acme/zig\" = \"0.17.1\"",
            "tools.zig",
            "tools.\"github:acme/zig\"",
        ),
        (
            "cargo-zigbuild",
            "\"aqua:rust-cross/cargo-zigbuild\" = \"0.24.1\" }\nrun",
            "\"github:acme/cargo-zigbuild\" = \"0.24.1\" }\nrun",
            "tools.\"aqua:rust-cross/cargo-zigbuild\"",
            "tools.\"github:acme/cargo-zigbuild\"",
        ),
    ];
    for (tool, from, to, lock_from, lock_to) in cases {
        let mut view = selected(BOTH)?;
        change(&mut view, "mise.toml", from, to)?;
        rekey_lock(&mut view, lock_from, lock_to)?;
        assert!(
            matches!(
                expected_files(&view),
                Err(GenerateError::Release(ReleaseError::Zigbuild(
                    ZigbuildToolsError::ToolMissing { tool: missing, .. }
                ))) if missing == tool
            ),
            "{tool}"
        );
    }
    Ok(())
}

#[test]
fn a_top_level_pin_of_a_selected_tool_is_gated_like_the_task_pins() -> TestResult {
    let top_level = |line: &str| -> Result<RepoView, Box<dyn Error>> {
        let mut view = selected(BOTH)?;
        change(&mut view, "mise.toml", "[tools]\n", &format!("[tools]\n{line}"))?;
        Ok(view)
    };
    workflow(&top_level(ZIG)?)?;
    let mut accepted = Vec::new();
    match expected_files(&top_level("zig = \"0.17\"\n")?) {
        Err(GenerateError::ReleaseToolVersionNotExact { tool: "zig", .. }) => {}
        other => accepted.push(format!("inexact: {:?}", other.err())),
    }
    let mut view = top_level("\"github:acme/zig\" = \"0.17.1\"\n")?;
    append_lock_rows(&mut view, "github:acme/zig", "0.17.1")?;
    match expected_files(&view) {
        Err(GenerateError::ReleaseToolKeyNotAccepted {
            tool: "zig",
            keys: &["zig", "core:zig"],
            ..
        }) => {}
        other => accepted.push(format!("key: {:?}", other.err())),
    }
    let mut view = top_level("zig = \"0.17.1\"\n\"core:zig\" = \"0.17.1\"\n")?;
    append_lock_rows(&mut view, "core:zig", "0.17.1")?;
    match expected_files(&view) {
        Err(GenerateError::ReleaseToolRepeated { tool: "zig", .. }) => {}
        other => accepted.push(format!("repeated: {:?}", other.err())),
    }
    assert!(accepted.is_empty(), "{accepted:?}");
    Ok(())
}
