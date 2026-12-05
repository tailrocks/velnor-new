// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    BOTH, CARGO_ZIG, TestResult, ZIG, ZIG_ARM, build, change, fixture, workflow, zig_arm_refused,
};
use crate::release_fixture::steps;
use crate::yaml_tree::Node;
use std::error::Error;
use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, RepoView};
use velnor_release::{ReleaseError, ZigbuildToolsError};

const TASK: &str = "\n[tasks.zigbuild-tools]\ntools = { zig = \"0.17.1\", \"aqua:rust-cross/cargo-zigbuild\" = \"0.24.1\" }\nrun = \"true\"\n";
const INSTALL: &str =
    "mise install --locked 'zig@0.17.1' 'aqua:rust-cross/cargo-zigbuild@0.24.1'";
const ACTIVATED_BUILD: &str =
    "mise exec 'zig@0.17.1' 'aqua:rust-cross/cargo-zigbuild@0.24.1' -- cargo zigbuild ";

fn selected(config: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut view = fixture(&format!(
        "zigbuild_tools_task = \"zigbuild-tools\"\n{config}"
    ))?;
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
        let setup = at("Install tools")?;
        let install = at("Install the zigbuild tools")?;
        assert_eq!(found[install].1.as_deref(), Some(INSTALL));
        let compile = found
            .iter()
            .position(|(_, run)| {
                run.as_deref()
                    .is_some_and(|run| run.starts_with(ACTIVATED_BUILD))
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
        build(&tree, id, "cargo build ", Some("rust"))?;
    }
    Ok(())
}

#[test]
fn selected_tools_need_their_exact_version_locked_with_a_checksum_on_each_runner() -> TestResult {
    let mut view = selected(BOTH)?;
    change(&mut view, "mise.lock", ZIG_ARM, "")?;
    assert!(zig_arm_refused(&view));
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
    crate::pipeline::pin_helper(&mut view, "0.1.116")?;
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
    crate::pipeline::pin_helper(&mut view, "0.1.116")?;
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

#[test]
fn a_task_defined_in_both_mise_configs_is_the_one_of_the_later_config() -> TestResult {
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
    with_dot_mise(&mut view, TASK)?;
    workflow(&view)?;
    Ok(())
}

#[test]
fn the_tools_of_a_task_defined_in_both_mise_configs_are_not_merged() -> TestResult {
    let mut view = selected(BOTH)?;
    with_dot_mise(
        &mut view,
        "[tasks.zigbuild-tools]\ntools = { \"aqua:rust-cross/cargo-zigbuild\" = \"0.24.1\" }\nrun = \"true\"\n",
    )?;
    assert!(matches!(
        expected_files(&view),
        Err(GenerateError::Release(ReleaseError::Zigbuild(
            ZigbuildToolsError::ToolMissing { tool: "zig", .. }
        )))
    ));
    Ok(())
}
