// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::{Command, Output};

use serde_json::Value;

use crate::io::Repo;

mod binary;
mod envdep;
mod evidence;
mod fixture;
mod grouped;
mod legacy_layout;
mod negative;
mod single_package;

fn helper(repo: &Repo, args: &[&str]) -> Output {
    helper_with_target(repo, args, None)
}

fn helper_with_target(repo: &Repo, args: &[&str], target: Option<&str>) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    velnor_test_support::keep_mise_cargo_home(&mut command);
    let mise_cargo_home = std::env::var_os("CARGO_HOME")
        .filter(|home| !home.is_empty())
        .unwrap_or_else(|| repo.root().join("cargo-home").into_os_string());
    command
        .args(args)
        .env("RUNNER_TEMP", repo.root().join("temp"))
        .env("CARGO_TERM_COLOR", "never")
        .env("GITHUB_OUTPUT", repo.root().join("outputs"))
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env("MISE_CARGO_HOME", mise_cargo_home)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("RUSTC_WRAPPER")
        .current_dir(repo.root());
    velnor_test_support::isolate_mise(&mut command, repo.root());
    if let Some(target) = target {
        command.env("CARGO_TARGET_DIR", repo.root().join(target));
    }
    if args.contains(&"decide") {
        command.env("HOME", repo.root());
    }
    let output = command.output().unwrap_or_else(|e| unreachable!("{e}"));
    velnor_test_support::assert_no_temporary_mise_links();
    output
}

fn success(output: &Output) {
    velnor_test_support::assert_no_temporary_mise_links();
    assert!(
        output.status.success(),
        "command failed with exit code {:?}",
        output.status.code()
    );
}

/// The vendored copy of `dep` stands in for a registry crate: the cache decision refuses a
/// checkout whose Cargo configuration replaces a source, so the replacement is a command line option.
fn build(repo: &Repo) {
    cargo_command(repo, &["build"]);
}

fn cargo_command(repo: &Repo, args: &[&str]) {
    let vendor = repo.root().join("vendor");
    for file in ["velnor-run.log", "velnor-invocations.jsonl"] {
        repo.write_unstaged(&format!("temp/{file}"), "");
    }
    let cargo = toolchain_binary("cargo");
    let rustc = toolchain_binary("rustc");
    let mut arguments = vec!["run", "--", cargo.as_str()];
    arguments.extend_from_slice(args);
    let vendor_config = format!("source.vendored.directory='{}'", vendor.display());
    arguments.extend_from_slice(&[
        "--offline",
        "--config",
        "source.crates-io.replace-with='vendored'",
        "--config",
        &vendor_config,
        "--message-format=json-render-diagnostics",
    ]);
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .args(&arguments)
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root().join("temp"))
        .env("CARGO_TERM_COLOR", "never")
        .env("GITHUB_OUTPUT", repo.root().join("outputs"))
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env("RUSTC", rustc)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("RUSTC_WRAPPER");
    velnor_test_support::isolate_mise(&mut command, repo.root());
    let output = command
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    success(&output);
}

fn toolchain_binary(name: &str) -> String {
    let output = Command::new("rustup")
        .args(["which", name])
        .output()
        .unwrap_or_else(|error| unreachable!("{error}"));
    success(&output);
    String::from_utf8(output.stdout)
        .unwrap_or_else(|error| unreachable!("{error}"))
        .trim()
        .to_owned()
}

fn units(repo: &Repo) -> Vec<(String, bool)> {
    let text = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let mut units = Vec::new();
    for line in text.lines() {
        let record: Value = serde_json::from_str(line).unwrap_or_else(|e| unreachable!("{e}"));
        for artifact in record["artifacts"].as_array().into_iter().flatten() {
            let package = artifact["package_id"].as_str().unwrap_or_default();
            units.push((package.to_owned(), artifact["fresh"] == true));
        }
    }
    units
}

#[test]
fn a_pruned_build_directory_leaves_every_dependency_fresh_for_the_next_build() {
    let repo = Repo::new("prune-fresh");
    repo.write(
        "Cargo.toml",
        "[package]\nname = 'leaf'\nversion = '0.1.0'\nedition = '2024'\n[dependencies]\ndep = '1.0.0'\n[workspace]\n",
    );
    repo.write("src/lib.rs", "pub fn leaf() -> u8 { dep::dep() }\n");
    repo.write(
        "vendor/dep/Cargo.toml",
        "[package]\nname = 'dep'\nversion = '1.0.0'\nedition = '2021'\nbuild = 'build.rs'\n",
    );
    repo.write("vendor/dep/build.rs", "fn main() {}\n");
    repo.write("vendor/dep/src/lib.rs", "pub fn dep() -> u8 { 1 }\n");
    repo.write(
        "vendor/dep/.cargo-checksum.json",
        "{\"files\":{},\"package\":null}\n",
    );
    build(&repo);
    assert!(units(&repo).iter().all(|(_, fresh)| !fresh));
    let decided = helper(&repo, &["cache", "decide", "--target-dir", "target"]);
    success(&decided);
    let stdout = String::from_utf8_lossy(&decided.stdout);
    assert!(stdout.contains("this run's dependency units"), "{stdout}");
    assert!(!repo.root().join("target/debug/incremental").exists());
    build(&repo);
    let unchanged = units(&repo);
    assert!(
        unchanged
            .iter()
            .any(|(package, fresh)| package.contains("#leaf@") && *fresh),
        "unchanged path library must stay fresh: {unchanged:?}"
    );
    repo.write_unstaged("src/lib.rs", "pub fn leaf() -> u8 { dep::dep() + 1 }\n");
    build(&repo);
    let units = units(&repo);
    assert!(
        units
            .iter()
            .any(|(package, fresh)| package.contains("#leaf@") && !*fresh),
        "edited path library must rebuild: {units:?}"
    );
    let dependencies: Vec<_> = units
        .iter()
        .filter(|(package, _)| !package.contains("#leaf@"))
        .collect();
    assert_eq!(
        dependencies.len(),
        2,
        "the build script and the library: {units:?}"
    );
    assert!(dependencies.iter().all(|(_, fresh)| *fresh), "{units:?}");
}
