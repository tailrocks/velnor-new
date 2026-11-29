// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::{Command, Output};

use serde_json::Value;

use crate::io::Repo;

fn helper(repo: &Repo, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    velnor_test_support::keep_mise_cargo_home(&mut command);
    command
        .args(args)
        .env("RUNNER_TEMP", repo.root().join("temp"))
        .env("CARGO_TERM_COLOR", "never")
        .env("GITHUB_OUTPUT", repo.root().join("outputs"))
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("RUSTC_WRAPPER")
        .current_dir(repo.root());
    if args.contains(&"decide") {
        command.env("HOME", repo.root());
    }
    command.output().unwrap_or_else(|e| unreachable!("{e}"))
}

fn success(output: &Output) {
    assert!(output.status.success(), "{output:?}");
}

/// The vendored copy of `dep` stands in for a registry crate: the cache decision refuses a
/// checkout whose Cargo configuration replaces a source, so the replacement is a command line option.
fn cargo(repo: &Repo, subcommand: &str) {
    let vendor = repo.root().join("vendor");
    for file in ["velnor-run.log", "velnor-invocations.jsonl"] {
        repo.write_unstaged(&format!("temp/{file}"), "");
    }
    let cargo = velnor_test_support::real_cargo_str();
    success(&helper(
        repo,
        &[
            "run",
            "--",
            &cargo,
            subcommand,
            "--offline",
            "--config",
            "source.crates-io.replace-with='vendored'",
            "--config",
            &format!("source.vendored.directory='{}'", vendor.display()),
            "--message-format=json-render-diagnostics",
        ],
    ));
}

fn build(repo: &Repo) {
    cargo(repo, "build");
}

fn check(repo: &Repo) {
    cargo(repo, "check");
}

fn vendor_dep(repo: &Repo) {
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
    vendor_dep(&repo);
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

#[test]
fn a_pruned_build_directory_leaves_a_checked_binary_only_package_fresh() {
    let repo = Repo::new("prune-fresh-binary");
    repo.write(
        "Cargo.toml",
        "[package]\nname = 'tool'\nversion = '0.1.0'\nedition = '2024'\n[dependencies]\ndep = '1.0.0'\n[workspace]\n",
    );
    repo.write(
        "src/main.rs",
        "fn main() { println!(\"{}\", dep::dep()); }\n",
    );
    vendor_dep(&repo);
    check(&repo);
    assert!(units(&repo).iter().all(|(_, fresh)| !fresh));
    success(&helper(
        &repo,
        &["cache", "decide", "--target-dir", "target"],
    ));
    check(&repo);
    let unchanged = units(&repo);
    assert!(
        unchanged
            .iter()
            .any(|(package, fresh)| package.contains("#tool@") && *fresh),
        "unchanged binary-only path package must stay fresh: {unchanged:?}"
    );
    assert!(unchanged.iter().all(|(_, fresh)| *fresh), "{unchanged:?}");
    repo.write_unstaged(
        "src/main.rs",
        "fn main() { println!(\"{}\", dep::dep() + 1); }\n",
    );
    check(&repo);
    let edited = units(&repo);
    assert!(
        edited
            .iter()
            .any(|(package, fresh)| package.contains("#tool@") && !*fresh),
        "edited binary-only path package must rebuild: {edited:?}"
    );
}
