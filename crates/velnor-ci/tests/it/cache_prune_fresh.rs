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
fn build(repo: &Repo) {
    cargo_command(repo, &["build"]);
}

fn cargo_command(repo: &Repo, args: &[&str]) {
    let vendor = repo.root().join("vendor");
    for file in ["velnor-run.log", "velnor-invocations.jsonl"] {
        repo.write_unstaged(&format!("temp/{file}"), "");
    }
    let cargo = velnor_test_support::real_cargo_str();
    let vendor_config = format!("source.vendored.directory='{}'", vendor.display());
    let mut command = vec!["run", "--", cargo.as_str()];
    command.extend_from_slice(args);
    command.extend_from_slice(&[
        "--offline",
        "--config",
        "source.crates-io.replace-with='vendored'",
        "--config",
        &vendor_config,
        "--message-format=json-render-diagnostics",
    ]);
    let output = helper(repo, &command);
    success(&output);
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

fn binary_check_metadata_and_build_script_remain_fresh() {
    let repo = Repo::new("prune-binary-check");
    repo.write("Cargo.toml", "[package]\nname = 'leaf'\nversion = '0.1.0'\nedition = '2024'\n[dependencies]\ndep = '1.0.0'\n[workspace]\n");
    repo.write(
        "build.rs",
        "fn main() { println!(\"cargo:rerun-if-changed=build.rs\"); }\n",
    );
    repo.write("src/main.rs", "fn main() { assert_eq!(dep::dep(), 1); }\n#[test]\nfn works() { assert_eq!(dep::dep(), 1); }\n");
    repo.write(
        "vendor/dep/Cargo.toml",
        "[package]\nname = 'dep'\nversion = '1.0.0'\nedition = '2021'\n",
    );
    repo.write("vendor/dep/src/lib.rs", "pub fn dep() -> u8 { 1 }\n");
    repo.write(
        "vendor/dep/.cargo-checksum.json",
        "{\"files\":{},\"package\":null}\n",
    );
    cargo_command(&repo, &["check"]);
    let check = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let mut records = check.clone();
    let mut products = Vec::new();
    for args in [
        &["check", "--tests"][..],
        &["build"][..],
        &["test", "--no-run"][..],
    ] {
        cargo_command(&repo, args);
        let record = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
            .unwrap_or_else(|error| unreachable!("{error}"));
        records.push_str(&record);
        products.push(record);
    }
    cargo_command(&repo, &["check"]);
    let before_prune = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    records.push_str(&before_prune);
    let artifacts = |record: &str| -> Vec<Value> {
        record
            .lines()
            .flat_map(|line| {
                let invocation: Value =
                    serde_json::from_str(line).unwrap_or_else(|error| unreachable!("{error}"));
                invocation["artifacts"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default()
            })
            .filter(|artifact| {
                artifact["package_id"]
                    .as_str()
                    .is_some_and(|id| id.contains("#leaf@"))
                    && artifact["target"]["kind"]
                        .as_array()
                        .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
            })
            .collect()
    };
    let hashes = |items: Vec<Value>| -> Vec<(String, bool)> {
        items
            .iter()
            .flat_map(|artifact| {
                let test = artifact["profile"]["test"] == true;
                artifact["filenames"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(move |name| {
                        let name = name.as_str()?;
                        Some((
                            velnor_ci::cache_prune::artifact_hash(name)?.to_owned(),
                            test,
                        ))
                    })
            })
            .collect()
    };
    let check_hashes = hashes(artifacts(&check));
    assert!(!check_hashes.is_empty());
    for artifact in artifacts(&check) {
        let filenames = artifact["filenames"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>();
        assert!(!filenames.is_empty(), "Cargo artifact has no filenames");
        assert!(
            filenames
                .iter()
                .any(|filename| filename.ends_with(".rmeta")),
            "Cargo artifact has no reported metadata output: {filenames:?}"
        );
        for filename in filenames
            .iter()
            .filter(|filename| filename.ends_with(".rmeta"))
        {
            fs::metadata(filename).unwrap_or_else(|error| unreachable!("{error}"));
        }
    }
    let test_hashes = hashes(artifacts(&products[0]));
    assert!(test_hashes.iter().any(|(_, test)| *test));
    let mut excluded: Vec<_> = test_hashes
        .into_iter()
        .filter(|(_, test)| *test)
        .map(|(hash, _)| hash)
        .collect();
    for record in &products[1..] {
        excluded.extend(hashes(artifacts(record)).into_iter().map(|(hash, _)| hash));
    }
    let build = repo.root().join("target/debug/build/leaf");
    excluded.extend(
        fs::read_dir(&build)
            .unwrap_or_else(|error| unreachable!("{error}"))
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                let fingerprint = fs::read_dir(path.join("fingerprint")).ok()?;
                fingerprint
                    .filter_map(Result::ok)
                    .any(|entry| entry.file_name().to_string_lossy().contains("bin-leaf"))
                    .then(|| path.file_name()?.to_str().map(str::to_owned))
                    .flatten()
            }),
    );
    excluded.retain(|hash| !check_hashes.iter().any(|(kept, _)| kept == hash));
    excluded.sort();
    excluded.dedup();
    assert!(
        excluded.len() >= 3,
        "missing distinct test and linked units: {excluded:?}"
    );
    for hash in &excluded {
        let unit = build.join(hash);
        assert!(
            unit.join("fingerprint").is_dir(),
            "missing fingerprint for {hash}"
        );
        assert!(
            fs::read_dir(unit.join("out"))
                .unwrap_or_else(|error| unreachable!("{error}"))
                .filter_map(Result::ok)
                .any(|entry| entry.path().extension().is_some_and(|ext| ext == "d")),
            "missing dep-info for {hash}"
        );
    }
    let unrelated = "deadbeefdeadbeef";
    repo.write_unstaged(
        &format!("target/debug/build/unrelated/{unrelated}/out/unrelated.d"),
        "stale",
    );
    repo.write_unstaged(
        &format!("target/debug/build/unrelated/{unrelated}/fingerprint/marker"),
        "stale",
    );
    assert!(
        repo.root()
            .join(format!(
                "target/debug/build/unrelated/{unrelated}/out/unrelated.d"
            ))
            .is_file()
    );
    repo.write_unstaged("temp/velnor-invocations.jsonl", &records);
    success(&helper(
        &repo,
        &["cache", "decide", "--target-dir", "target"],
    ));
    let retained: Vec<_> = check_hashes
        .iter()
        .map(|(hash, _)| {
            let unit = build.join(hash);
            (
                unit.join("fingerprint").is_dir(),
                fs::read_dir(unit.join("out")).ok().is_some_and(|entries| {
                    entries.filter_map(Result::ok).any(|entry| {
                        entry.path().extension().is_some_and(|ext| ext == "rmeta")
                            && entry.metadata().is_ok()
                    })
                }),
            )
        })
        .collect();
    for hash in &excluded {
        assert!(!build.join(hash).exists(), "unit retained for {hash}");
    }
    assert!(
        !repo
            .root()
            .join(format!("target/debug/build/unrelated/{unrelated}"))
            .exists()
    );
    cargo_command(&repo, &["check"]);
    let unchanged = units(&repo);
    let repeated = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(
        artifacts(&repeated)
            .iter()
            .any(|artifact| artifact["fresh"] == true
                && artifact["filenames"].as_array().is_some_and(|files| files
                    .iter()
                    .any(|file| file.as_str().is_some_and(|name| name.ends_with(".rmeta"))))),
        "binary must stay fresh: {unchanged:?}"
    );
    assert!(
        unchanged
            .iter()
            .any(|(package, fresh)| package.contains("#dep@") && *fresh),
        "registry dependency must stay fresh: {unchanged:?}"
    );
    assert!(
        retained
            .iter()
            .all(|(fingerprint, metadata)| *fingerprint && *metadata),
        "metadata and fingerprint must survive pruning: {retained:?}"
    );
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
    binary_check_metadata_and_build_script_remain_fresh();
}
