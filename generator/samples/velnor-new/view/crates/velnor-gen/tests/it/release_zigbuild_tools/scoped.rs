// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::release_fixture::steps;
use crate::yaml_tree::{Node, parse};
use velnor_gen::GenerateError;
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath, RepoView};
use velnor_release::ReleaseError;

use super::{BOTH, CARGO_ZIG, TestResult, ZIG, build, change, fixture, planned_files};

mod alternate;

const SELECTOR: &str = "zigbuild_tools_task = \"release:cross\"\n";
const TASK: &str = "[tasks.\"release:cross\"]";
const PINS: &str = r#"tools = { zig = "0.88.7", "aqua:rust-cross/cargo-zigbuild" = "0.57.9" }"#;
const TASK_RUN: &str = "named-task-must-never-run";
const ZIG_LOCK: &str = "[[tools.zig]]\nversion = \"0.88.7\"\n";
const X64_ZIG: &str = "[tools.zig.\"platforms.linux-x64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n";
const ARM_ZIG: &str = "[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n";
const LOCK_VERSION: &str = "lockfile_version = 3\n";
const BUILD: &str = "bash -c \"$VELNOR_ZIGBUILD\" -- ";

fn scoped_fixture() -> Result<RepoView, Box<dyn std::error::Error>> {
    let mut view = fixture(&format!("{SELECTOR}{BOTH}"))?;
    change(&mut view, "mise.toml", ZIG, "")?;
    change(&mut view, "mise.toml", CARGO_ZIG, "")?;
    let base = String::from_utf8(view.files[&RepoPath::new("mise.toml")?].clone())?;
    view.files.insert(
        RepoPath::new("mise.toml")?,
        format!(
            "{base}\n{TASK}\n{PINS}\nrun = \"{TASK_RUN}\"\n\n[tasks.unrelated]\ntools = {{ unrelated = \"3.1.9\" }}\n"
        ).into_bytes(),
    );
    change(
        &mut view,
        "mise.lock",
        "[[tools.mr-boxington]]",
        &format!("{LOCK_VERSION}\n[[tools.mr-boxington]]"),
    )?;
    change(
        &mut view,
        "mise.lock",
        "[[tools.zig]]\nversion = \"0.17.1\"\n",
        ZIG_LOCK,
    )?;
    change(
        &mut view,
        "mise.lock",
        "[[tools.\"aqua:rust-cross/cargo-zigbuild\"]]\nversion = \"0.24.1\"",
        "[[tools.\"aqua:rust-cross/cargo-zigbuild\"]]\nversion = \"0.57.9\"",
    )?;
    change(
        &mut view,
        "mise.lock",
        ZIG_LOCK,
        &format!(
            "[[tools.unrelated]]\nversion = \"3.1.9\"\n[tools.unrelated.\"platforms.linux-x64\"]\nchecksum = \"invalid\"\n\n{ZIG_LOCK}"
        ),
    )?;
    Ok(view)
}

fn assert_scoped_arm_build(view: &RepoView) -> TestResult {
    let files = planned_files(view)?;
    let tree = parse(files.get(&RELEASE_WORKFLOW_PATH).ok_or("no workflow")?)?;
    build(&tree, "build-app-linux-arm64", BUILD, None)
}

#[test]
fn scoped_musl_reads_only_the_exact_pair_after_the_standard_setup() -> TestResult {
    let view = scoped_fixture()?;
    let files = planned_files(&view)?;
    let workflow = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no workflow")?;
    let tree = parse(workflow)?;
    for (id, triple) in [
        ("build-app-linux-x64", "x86_64-unknown-linux-musl"),
        ("build-app-linux-arm64", "aarch64-unknown-linux-musl"),
    ] {
        build(&tree, id, BUILD, None)?;
        let job = tree.at(&["jobs", id]).ok_or("missing scoped build")?;
        let compile = steps(job)
            .iter()
            .find(|step| {
                step.get("run")
                    .and_then(Node::text)
                    .is_some_and(|run| run.starts_with(BUILD))
            })
            .ok_or("missing scoped command")?;
        let value = |name| compile.at(&["env", name]).and_then(Node::text);
        assert_eq!(value("VELNOR_ZIGBUILD_TASK"), Some("release:cross"));
        assert_eq!(value("VELNOR_ZIGBUILD_ZIG"), Some("zig"));
        assert_eq!(
            value("VELNOR_ZIGBUILD_CARGO"),
            Some("aqua:rust-cross/cargo-zigbuild")
        );
        let script = value("VELNOR_ZIGBUILD").ok_or("missing scoped execution")?;
        assert!(script.contains("mise --no-config --no-env --no-hooks config get --file \"$config\" \"tasks.\\\"$VELNOR_ZIGBUILD_TASK\\\".tools.\\\"$1\\\"\""));
        assert!(script.contains("zig=$(version \"$VELNOR_ZIGBUILD_ZIG\")"));
        assert!(script.contains("cargo_zigbuild=$(version \"$VELNOR_ZIGBUILD_CARGO\")"));
        assert!(script.contains("exec mise --locked exec --no-deps \"$VELNOR_ZIGBUILD_ZIG@$zig\" \"$VELNOR_ZIGBUILD_CARGO@$cargo_zigbuild\" -- cargo zigbuild \"$@\""));
        assert_eq!(
            compile.get("run").and_then(Node::text),
            Some(format!("{BUILD}--release --locked --manifest-path Cargo.toml --package app --bin app --target {triple} --target-dir target").as_str()),
        );
    }
    for forbidden in [
        TASK_RUN,
        "include-task-tools",
        "mise run",
        "0.17.1",
        "0.24.1",
        "unrelated@",
    ] {
        assert!(
            !workflow.contains(forbidden),
            "unexpected {forbidden} in release"
        );
    }
    assert!(!workflow.contains("musl-tools"));
    assert!(!workflow.contains("TARGET_CC"));
    Ok(())
}

#[test]
fn scoped_musl_requires_the_selected_task_in_tracked_root_mise_toml() -> TestResult {
    let mut view = scoped_fixture()?;
    change(&mut view, "mise.toml", TASK, "[tasks.another]")?;
    assert!(matches!(
        planned_files(&view),
        Err(GenerateError::ReleaseToolsTaskMissing { task }) if task == "release:cross"
    ));
    let mut view = scoped_fixture()?;
    let config = RepoPath::new("mise.toml")?;
    view.tracked_paths.remove(&config);
    assert!(matches!(
        planned_files(&view),
        Err(GenerateError::ReleaseToolsTaskMissing { task }) if task == "release:cross"
    ));
    Ok(())
}

#[test]
fn scoped_musl_requires_exact_version_and_checked_download_on_the_release_runner() -> TestResult {
    let mut view = scoped_fixture()?;
    change(
        &mut view,
        "mise.lock",
        ZIG_LOCK,
        "[[tools.zig]]\nversion = \"0.88.8\"\nspecifiers = [\"0.88.7\"]\n",
    )?;
    assert!(matches!(
        planned_files(&view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "zig",
            runner: "ubuntu-24.04"
        })
    ));

    let mut view = scoped_fixture()?;
    change(
        &mut view,
        "mise.lock",
        ARM_ZIG,
        "[tools.zig.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/tool\"\n",
    )?;
    assert!(matches!(
        planned_files(&view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "zig",
            runner: "ubuntu-24.04-arm"
        })
    ));
    Ok(())
}

#[test]
fn scoped_musl_refuses_competing_bound_backends() -> TestResult {
    let mut view = scoped_fixture()?;
    let checked = format!("{ZIG_LOCK}backend = \"core:zig\"\nspecifiers = [\"0.88.7\"]\n");
    let decoy = format!(
        "{ZIG_LOCK}backend = \"github:example/zig\"\nspecifiers = [\"0.88.7\"]\n\n{X64_ZIG}\n{ARM_ZIG}\n"
    );
    change(
        &mut view,
        "mise.lock",
        ZIG_LOCK,
        &format!("{decoy}{checked}"),
    )?;
    assert!(matches!(
        planned_files(&view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "zig",
            runner: "ubuntu-24.04"
        })
    ));
    change(&mut view, "mise.lock", &decoy, "")?;
    assert_scoped_arm_build(&view)
}

#[test]
fn scoped_musl_refuses_competing_legacy_prefix_matches() -> TestResult {
    let mut view = scoped_fixture()?;
    change(&mut view, "mise.lock", LOCK_VERSION, "")?;
    let decoy = format!("[[tools.zig]]\nversion = \"0.88.70\"\n\n{X64_ZIG}\n{ARM_ZIG}\n");
    change(
        &mut view,
        "mise.lock",
        ZIG_LOCK,
        &format!("{decoy}{ZIG_LOCK}"),
    )?;
    assert!(matches!(
        planned_files(&view),
        Err(GenerateError::ReleaseToolMissing {
            tool: "zig",
            runner: "ubuntu-24.04"
        })
    ));
    change(&mut view, "mise.lock", &decoy, "")?;
    assert_scoped_arm_build(&view)
}

#[test]
fn scoped_musl_refuses_a_top_level_platform_exclusion() -> TestResult {
    let mut view = scoped_fixture()?;
    change(
        &mut view,
        "mise.toml",
        "[tools]\n",
        "[tools]\nzig = { version = \"0.88.7\", os = [\"linux/x64\"] }\n",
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
fn scoped_musl_refuses_inherited_top_level_backend_options() -> TestResult {
    let mut view = scoped_fixture()?;
    let tool = "aqua:rust-cross/cargo-zigbuild";
    let configured = format!("{tool:?} = {{ version = \"0.57.9\", libc = \"gnu\" }}\n");
    change(
        &mut view,
        "mise.toml",
        "[tools]\n",
        &format!("[tools]\n{configured}"),
    )?;
    let entry = format!("[[tools.{tool:?}]]\n");
    let decoy = format!(
        concat!(
            "{entry}version = \"0.57.10\"\nspecifiers = [\"0.57.9\"]\noptions = {{ libc = \"gnu\" }}\n\n",
            "[tools.{tool:?}.\"platforms.linux-x64\"]\nurl = \"https://example.invalid/zigbuild-x64\"\nchecksum = \"sha256:abcd\"\n\n",
            "[tools.{tool:?}.\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/zigbuild-arm64\"\nchecksum = \"sha256:abcd\"\n\n",
        ),
        entry = entry,
        tool = tool,
    );
    change(&mut view, "mise.lock", &entry, &format!("{decoy}{entry}"))?;
    assert!(matches!(
        planned_files(&view),
        Err(GenerateError::ReleaseTaskToolHasOptions {
            tool: "aqua:rust-cross/cargo-zigbuild",
            runner: "ubuntu-24.04"
        })
    ));
    change(
        &mut view,
        "mise.toml",
        &configured,
        &format!("{tool:?} = \"0.57.9\"\n"),
    )?;
    change(&mut view, "mise.lock", &decoy, "")?;
    assert_scoped_arm_build(&view)
}

#[test]
fn scoped_musl_refuses_unsafe_selectors_and_nonliteral_versions() -> TestResult {
    for selector in [
        "",
        "-task",
        "task.with.dot",
        "task::other",
        "task $(echo bad)",
    ] {
        let mut view = scoped_fixture()?;
        change(
            &mut view,
            ".velnor/release.toml",
            SELECTOR,
            &format!("zigbuild_tools_task = {selector:?}\n"),
        )?;
        assert!(
            matches!(
                planned_files(&view),
                Err(GenerateError::Release(ReleaseError::InvalidToml { .. }))
            ),
            "accepted selector {selector:?}"
        );
    }
    for value in [
        "\"0.88\"",
        "\"latest\"",
        "\"{{ tool_version }}\"",
        "[\"0.88.7\"]",
        "{ version = \"0.88.7\" }",
    ] {
        let mut view = scoped_fixture()?;
        change(
            &mut view,
            "mise.toml",
            "zig = \"0.88.7\"",
            &format!("zig = {value}"),
        )?;
        assert!(
            matches!(
                planned_files(&view),
                Err(GenerateError::ReleaseTaskToolNotExact { tool: "zig", .. })
            ),
            "accepted Zig request {value}"
        );
    }
    Ok(())
}

#[test]
fn gnu_ignores_scoped_tool_data_and_musl_requires_an_opt_in_to_use_it() -> TestResult {
    let mut view = scoped_fixture()?;
    change(
        &mut view,
        ".velnor/release.toml",
        BOTH,
        &format!("{BOTH}target = \"gnu\"\n"),
    )?;
    change(&mut view, "mise.toml", TASK, "[tasks.another]")?;
    let files = planned_files(&view)?;
    let workflow = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no workflow")?;
    let tree = parse(workflow)?;
    for id in ["build-app-linux-x64", "build-app-linux-arm64"] {
        build(&tree, id, "cargo build ", Some("rust"))?;
    }
    assert!(!workflow.contains("VELNOR_ZIGBUILD"));

    let mut view = scoped_fixture()?;
    change(&mut view, ".velnor/release.toml", SELECTOR, "")?;
    assert!(matches!(
        planned_files(&view),
        Err(GenerateError::ReleaseToolMissing { tool: "zig", .. })
    ));
    Ok(())
}
