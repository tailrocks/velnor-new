// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoPath;
use velnor_rust::DetectError;

use crate::archive::jobs_of;
use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};

#[test]
fn setups_install_only_needed_declared_targets_after_excluding_the_host() -> TestResult {
    let file = RepoPath::new("rust-toolchain.toml")?;
    let mut declared = view(
        &["Cargo.toml"],
        Some(b"shape = \"lint-test\"\nrunner = \"ubuntu-26.04\"\nhosted = true\n"),
    )?;
    declared.tracked_paths.insert(file.clone());
    declared.files.insert(
        file,
        b"[toolchain]\nchannel = \"1.99.1\"\ncomponents = [\"llvm-tools\"]\ntargets = [\"x86_64-unknown-linux-gnu\", \"x86_64-unknown-linux-musl\"]\n".to_vec(),
    );
    let cargo_config = RepoPath::new(".cargo/config.toml")?;
    declared.tracked_paths.insert(cargo_config.clone());
    declared.files.insert(
        cargo_config,
        b"[build]\ntarget = [\"x86_64-unknown-linux-gnu\", \"x86_64-unknown-linux-musl\"]\n".to_vec(),
    );
    let text = workflow(&declared)?;
    let jobs = jobs_of(&text);
    let runs: Vec<&str> = jobs
        .iter()
        .flat_map(|(_, block)| target_additions(block))
        .collect();
    assert_eq!(
        runs,
        ["x86_64-unknown-linux-musl"; 3]
    );
    let components: Vec<&str> = jobs
        .iter()
        .flat_map(|(_, block)| {
            block
                .lines()
                .filter_map(|line| line.trim().strip_prefix("run: rustup component add "))
        })
        .collect();
    assert_eq!(components, ["clippy llvm-tools rustfmt"; 3]);
    Ok(())
}

#[test]
fn a_host_tuple_never_adds_a_rustup_target() -> TestResult {
    let toolchain = RepoPath::new("rust-toolchain.toml")?;
    let cargo_config = RepoPath::new(".cargo/config.toml")?;
    let mut declared = view(&["Cargo.toml"], None)?;
    declared.tracked_paths.insert(toolchain.clone());
    declared.files.insert(
        toolchain,
        b"[toolchain]\nchannel = \"1.99.1\"\ntargets = [\"wasm32-unknown-unknown\"]\n".to_vec(),
    );
    declared.tracked_paths.insert(cargo_config.clone());
    declared
        .files
        .insert(cargo_config, b"[build]\ntarget = \"host-tuple\"\n".to_vec());
    let jobs = jobs_of(&workflow(&declared)?);
    assert!(
        jobs.iter()
            .all(|(_, block)| target_additions(block).next().is_none())
    );
    Ok(())
}

#[test]
fn an_arbitrary_runner_keeps_an_explicit_host_triple_as_a_required_target() -> TestResult {
    let toolchain = RepoPath::new("rust-toolchain.toml")?;
    let cargo_config = RepoPath::new(".cargo/config.toml")?;
    let mut declared = view(&["Cargo.toml"], Some(b"runner = \"custom-linux-builder\"\n"))?;
    declared.tracked_paths.insert(toolchain.clone());
    declared.files.insert(
        toolchain,
        b"[toolchain]\nchannel = \"1.99.1\"\ntargets = [\"x86_64-unknown-linux-gnu\", \"x86_64-unknown-linux-musl\"]\n".to_vec(),
    );
    declared.tracked_paths.insert(cargo_config.clone());
    declared.files.insert(
        cargo_config,
        b"[build]\ntarget = \"x86_64-unknown-linux-gnu\"\n".to_vec(),
    );
    let jobs = jobs_of(&workflow(&declared)?);
    let runs: Vec<&str> = jobs
        .iter()
        .flat_map(|(_, block)| target_additions(block))
        .collect();
    assert_eq!(runs, ["x86_64-unknown-linux-gnu"]);
    Ok(())
}

#[test]
fn policy_setup_does_not_install_targets_needed_by_root_builds() -> TestResult {
    let mut declared = view(
        &["Cargo.toml"],
        Some(b"shape = \"lint-test\"\n[policy]\ndeny = true\n"),
    )?;
    let toolchain = RepoPath::new("rust-toolchain.toml")?;
    declared.tracked_paths.insert(toolchain.clone());
    declared.files.insert(
        toolchain,
        b"[toolchain]\nchannel = \"1.99.1\"\ntargets = [\"wasm32-unknown-unknown\"]\n".to_vec(),
    );
    let cargo_config = RepoPath::new(".cargo/config.toml")?;
    declared.tracked_paths.insert(cargo_config.clone());
    declared.files.insert(
        cargo_config,
        b"[build]\ntarget = \"wasm32-unknown-unknown\"\n".to_vec(),
    );
    let deny_config = RepoPath::new("deny.toml")?;
    declared.tracked_paths.insert(deny_config.clone());
    declared.files.insert(deny_config, Vec::new());
    let mise = RepoPath::new("mise.toml")?;
    let mut mise_text = String::from_utf8(declared.files.remove(&mise).ok_or("no mise.toml")?)?;
    mise_text.push_str("cargo-deny = \"0.20.2\"\n");
    declared.files.insert(mise, mise_text.into_bytes());
    let jobs = jobs_of(&workflow(&declared)?);
    let policy = jobs
        .iter()
        .find(|(id, _)| id == "policy")
        .map(|(_, block)| block.as_str())
        .ok_or("no policy job")?;
    assert!(policy.contains("cargo-deny"), "{policy}");
    assert!(target_additions(policy).next().is_none(), "{policy}");
    let root_targets: Vec<&str> = jobs
        .iter()
        .filter(|(id, _)| id == "rust-lint" || id == "rust-test")
        .flat_map(|(_, block)| target_additions(block))
        .collect();
    assert_eq!(
        root_targets,
        ["wasm32-unknown-unknown"; 2]
    );
    Ok(())
}

#[test]
fn grouped_and_audit_setups_union_only_the_roots_they_serve() -> TestResult {
    let config = b"shape = \"lint-test\"\n[[workspace_groups]]\nname = \"tools\"\nroots = [\"tools/a\", \"tools/b\"]\n";
    let mut declared = view(
        &[
            "tools/a/Cargo.toml",
            "tools/b/Cargo.toml",
            "other/Cargo.toml",
        ],
        Some(config),
    )?;
    let toolchain = RepoPath::new("rust-toolchain.toml")?;
    declared.tracked_paths.insert(toolchain.clone());
    declared.files.insert(
        toolchain,
        b"[toolchain]\nchannel = \"1.99.1\"\ntargets = [\"x86_64-unknown-linux-musl\", \"wasm32-unknown-unknown\", \"aarch64-unknown-linux-gnu\", \"wasm32-unknown-unknown\"]\n".to_vec(),
    );
    for (file, target) in [
        (
            "tools/a/.cargo/config.toml",
            "x86_64-unknown-linux-musl",
        ),
        ("tools/b/.cargo/config.toml", "wasm32-unknown-unknown"),
        (
            "other/.cargo/config.toml",
            "aarch64-unknown-linux-gnu",
        ),
    ] {
        let file = RepoPath::new(file)?;
        declared.tracked_paths.insert(file.clone());
        declared.files.insert(
            file,
            format!("[build]\ntarget = \"{target}\"\n").into_bytes(),
        );
    }
    let jobs = jobs_of(&workflow(&declared)?);
    let group = jobs
        .iter()
        .filter(|(id, _)| id.contains("tools"))
        .flat_map(|(_, block)| target_additions(block))
        .collect::<Vec<_>>();
    assert_ne!(group, [] as [&str; 0]);
    assert!(group.iter().all(|target| {
        matches!(
            *target,
            "wasm32-unknown-unknown x86_64-unknown-linux-musl"
        )
    }));
    let audit = jobs
        .iter()
        .find(|(id, _)| id == "rust-inputs-audit")
        .map(|(_, block)| target_additions(block).collect::<Vec<_>>())
        .ok_or("no inputs audit job")?;
    assert_eq!(
        audit,
        ["aarch64-unknown-linux-gnu wasm32-unknown-unknown x86_64-unknown-linux-musl"]
    );
    let other: Vec<_> = jobs
        .iter()
        .filter(|(id, _)| id.ends_with("-other"))
        .collect();
    assert_eq!(
        other.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
        ["rust-lint-other", "rust-test-other"]
    );
    for (_, block) in other {
        assert_eq!(
            target_additions(block).collect::<Vec<_>>(),
            ["aarch64-unknown-linux-gnu"]
        );
    }
    Ok(())
}

fn target_additions(block: &str) -> impl Iterator<Item = &str> {
    block
        .lines()
        .filter_map(|line| line.trim().strip_prefix("run: rustup target add "))
}

fn profile_workflow(profile: &str) -> Result<String, Box<dyn std::error::Error>> {
    let file = RepoPath::new("rust-toolchain.toml")?;
    let mut declared = view(&["Cargo.toml"], Some(b"shape = \"lint-test\"\n"))?;
    declared.tracked_paths.insert(file.clone());
    declared.files.insert(
        file,
        format!("[toolchain]\nchannel = \"1.99.1\"\nprofile = \"{profile}\"\n").into_bytes(),
    );
    workflow(&declared)
}

#[test]
fn a_default_profile_adds_its_docs_and_a_minimal_one_adds_nothing() -> TestResult {
    let default = profile_workflow("default")?;
    assert!(
        default.contains("run: rustup component add clippy rust-docs rustfmt"),
        "{default}"
    );
    let minimal = profile_workflow("minimal")?;
    assert!(
        minimal.contains("run: rustup component add clippy rustfmt\n"),
        "{minimal}"
    );
    assert!(!minimal.contains("rust-docs"));
    Ok(())
}

fn lane_step_order(
    profile: &str,
    before: &str,
) -> Result<(usize, usize), Box<dyn std::error::Error>> {
    let file = RepoPath::new("rust-toolchain.toml")?;
    let mut declared = view(&["Cargo.toml", "lab/Cargo.toml"], None)?;
    pin_helper(&mut declared, "0.1.104")?;
    declared.tracked_paths.insert(file.clone());
    declared.files.insert(
        file,
        format!("[toolchain]\nchannel = \"1.99.1\"\nprofile = \"{profile}\"\n").into_bytes(),
    );
    let jobs = jobs_of(&workflow(&declared)?);
    let (_, lane) = jobs
        .iter()
        .find(|(id, _)| id == "rust-lab")
        .ok_or("no lab lane")?;
    let names: Vec<&str> = lane
        .lines()
        .filter_map(|line| {
            line.strip_prefix("      - name: ")
                .or_else(|| line.strip_prefix("        name: "))
        })
        .collect();
    let at = |name: &str| names.iter().position(|found| *found == name);
    let save = at("Save the tools cache").ok_or("no tools save")?;
    let prepare = at(before).ok_or("no prepare")?;
    Ok((save, prepare))
}

#[test]
fn a_complete_profile_installs_its_components_before_the_tools_cache_is_saved() -> TestResult {
    let (save, prepare) = lane_step_order("complete", "velnor-ci prepare components")?;
    assert!(prepare < save, "prepare at {prepare}, tools save at {save}");
    let (_, last) = lane_step_order("complete", "velnor-ci prepare")?;
    assert!(save < last, "tools save at {save}, prepare at {last}");
    Ok(())
}

#[test]
fn a_default_or_minimal_profile_keeps_saving_the_tools_cache_before_prepare() -> TestResult {
    for profile in ["default", "minimal"] {
        let (save, prepare) = lane_step_order(profile, "velnor-ci prepare")?;
        assert!(
            save < prepare,
            "{profile}: tools save at {save}, prepare at {prepare}"
        );
    }
    Ok(())
}

#[test]
fn a_profile_rustup_does_not_know_is_an_error() -> TestResult {
    let file = RepoPath::new("rust-toolchain.toml")?;
    let mut declared = view(&["Cargo.toml"], None)?;
    declared.tracked_paths.insert(file.clone());
    declared.files.insert(
        file,
        b"[toolchain]\nchannel = \"1.99.1\"\nprofile = \"everything\"\n".to_vec(),
    );
    assert!(matches!(
        expected_files(&declared),
        Err(GenerateError::Detect(DetectError::Invalid { .. }))
    ));
    Ok(())
}
