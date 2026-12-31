// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;

use serde_json::Value;
use velnor_ci::setup::RUSTUP_AUTO_INSTALL;

use super::Repo;
use super::binary::prune_binary_fixture;
use super::evidence::{dep_info_paths, fingerprint_path};
use super::fixture::{binary_fixture, cargo_command, cargo_command_for, scripted_binary_fixture};

#[derive(Clone, Copy, Debug)]
enum MissingProof {
    OwnScript,
    Outside,
    Legacy,
    Stale,
    ChangedConfig,
    ChangedCargoHome,
    ForgedRoot,
    ForgedArgv,
    ForgedEnvironment,
    Unsupported,
}

#[test]
fn unproven_binary_and_script_units_are_pruned_with_library_controls_fresh() {
    for case in [
        MissingProof::OwnScript,
        MissingProof::Outside,
        MissingProof::Legacy,
        MissingProof::Stale,
        MissingProof::ChangedConfig,
    ] {
        verify_missing_proof(case);
    }
}

#[test]
fn changed_record_root_cannot_retain_metadata() {
    verify_missing_proof(MissingProof::ForgedRoot);
}

#[test]
fn changed_record_argv_cannot_retain_metadata() {
    verify_missing_proof(MissingProof::ForgedArgv);
}

#[test]
fn changed_record_environment_cannot_retain_metadata() {
    verify_missing_proof(MissingProof::ForgedEnvironment);
}

#[test]
fn unsupported_launch_cannot_retain_metadata() {
    verify_missing_proof(MissingProof::Unsupported);
}

#[test]
fn changed_captured_home_config_cannot_retain_metadata() {
    verify_missing_proof(MissingProof::ChangedCargoHome);
}

fn verify_missing_proof(case: MissingProof) {
    let scripted = matches!(
        case,
        MissingProof::OwnScript
            | MissingProof::Outside
            | MissingProof::Legacy
            | MissingProof::Stale
    );
    let repo = if scripted {
        scripted_binary_fixture()
    } else {
        binary_fixture()
    };
    if matches!(case, MissingProof::ChangedCargoHome) {
        repo.write_unstaged("cargo-home/config.toml", "[term]\nverbose = false\n");
    }
    let _sibling = if matches!(case, MissingProof::Outside) {
        let sibling = add_outside_sibling(&repo);
        assert!(matches!(
            velnor_gen::io::write_metadata(repo.root()),
            Err(velnor_gen::io::Error::Metadata(
                velnor_rust::MetadataError::OutsideRepository(_)
            ))
        ));
        Some(sibling)
    } else {
        None
    };
    if matches!(case, MissingProof::Unsupported) {
        super::fixture::unsupported_launch(&repo);
    } else if matches!(case, MissingProof::ChangedConfig) {
        cargo_command_with_config_change(&repo);
    } else {
        cargo_command(&repo, &["check"]);
    }
    let text = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let mut invocation: Value =
        serde_json::from_str(text.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert_eq!(invocation["capture_complete"], true);
    assert!(repo.root().join("Cargo.lock").is_file());
    assert!(
        invocation["argv"]
            .as_array()
            .is_some_and(|args| args.iter().any(|arg| arg == "--locked"))
    );
    alter_proof(case, &repo, &mut invocation);
    let bin_metadata = binary_metadata(&invocation);
    let build_script = build_script(&invocation);
    assert!(
        !bin_metadata.is_empty(),
        "Cargo reported no binary metadata"
    );
    if scripted {
        assert!(build_script.0.is_some(), "Cargo reported no build script");
        assert!(
            build_script.1.is_some(),
            "Cargo reported no build-script run"
        );
    }
    for (_, path) in &bin_metadata {
        assert!(path.is_file(), "binary metadata missing before save");
    }
    let original_lock =
        fs::read(repo.root().join("Cargo.lock")).unwrap_or_else(|error| unreachable!("{error}"));
    let config = fs::read_to_string(repo.root().join(".cargo/config.toml"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    assert!(config.contains("offline = true"));
    if matches!(case, MissingProof::ChangedConfig) {
        assert!(config.contains("opt-level = 1"));
    }
    let records = serde_json::to_string(&invocation)
        .unwrap_or_else(|error| unreachable!("cannot serialize invocation: {error}"));
    prune_binary_fixture(&repo, &(records + "\n"));
    assert_eq!(
        fs::read(repo.root().join("Cargo.lock"))
            .unwrap_or_else(|error| unreachable!("cannot reread Cargo.lock: {error}")),
        original_lock
    );
    assert!(
        !repo
            .root()
            .join("owned-target/debug/build/unrelated/deadbeefdeadbeef")
            .exists(),
        "unused fingerprint and dep-info survived pruning"
    );
    for (hash, path) in bin_metadata {
        assert!(fingerprint_path(&repo, &hash).is_none());
        assert_eq!(dep_info_paths(&repo, &hash).len(), 0);
        assert!(!path.exists());
    }
    let (script_hash, script_run) = build_script;
    if let Some(hash) = script_hash {
        assert!(fingerprint_path(&repo, &hash).is_none());
        assert_eq!(dep_info_paths(&repo, &hash).len(), 0);
    }
    if let Some(out_dir) = script_run {
        assert!(!out_dir.exists());
    }
    verify_library_control_is_fresh(&repo, case);
}

fn alter_proof(case: MissingProof, repo: &Repo, invocation: &mut Value) {
    match case {
        MissingProof::OwnScript => {
            assert!(invocation["provenance"].is_object());
        }
        MissingProof::Outside | MissingProof::ChangedConfig | MissingProof::Unsupported => {
            assert!(invocation["provenance"].is_null());
        }
        MissingProof::ChangedCargoHome => {
            assert!(invocation["provenance"].is_object());
            repo.write_unstaged("cargo-home/config.toml", "[term]\nverbose = true\n");
        }
        MissingProof::Legacy => {
            invocation
                .as_object_mut()
                .unwrap_or_else(|| unreachable!("invocation is not an object"))
                .remove("provenance");
        }
        MissingProof::Stale => invocation["provenance"]["digest"] = Value::String("0".repeat(64)),
        MissingProof::ForgedRoot | MissingProof::ForgedArgv | MissingProof::ForgedEnvironment => {
            assert!(invocation["provenance"].is_object());
            let proof = invocation["provenance"].to_string();
            assert!(!proof.contains("--locked"));
            assert!(!proof.contains("CARGO_TERM_COLOR"));
            match case {
                MissingProof::ForgedRoot => {
                    invocation["root"] =
                        Value::String(repo.root().join("bin").display().to_string());
                }
                MissingProof::ForgedArgv => invocation["argv"]
                    .as_array_mut()
                    .unwrap_or_else(|| unreachable!())
                    .push(Value::String("--all-targets".into())),
                MissingProof::ForgedEnvironment => {
                    invocation["execution"]["CARGO_TERM_COLOR"] = Value::String("never".into());
                }
                _ => unreachable!(),
            }
        }
    }
}

fn verify_library_control_is_fresh(repo: &Repo, case: MissingProof) {
    cargo_command_for(repo, "control-lib", &["check"]);
    let repeated = fs::read_to_string(repo.root().join("temp/velnor-invocations.jsonl"))
        .unwrap_or_else(|error| unreachable!("{error}"));
    let repeated: Value =
        serde_json::from_str(repeated.trim()).unwrap_or_else(|error| unreachable!("{error}"));
    assert!(
        repeated["artifacts"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|artifact| artifact["manifest_path"]
                .as_str()
                .is_some_and(|path| path.ends_with("/control/Cargo.toml"))
                && artifact["fresh"] == true),
        "ordinary library control was not fresh after save: {case:?}; {:?}",
        repeated["artifacts"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|artifact| (
                artifact["manifest_path"].as_str().unwrap_or_default(),
                artifact["target"]["kind"].clone(),
                artifact["fresh"].as_bool(),
            ))
            .collect::<Vec<_>>()
    );
}

fn binary_metadata(invocation: &Value) -> Vec<(String, std::path::PathBuf)> {
    invocation["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|artifact| {
            artifact["manifest_path"]
                .as_str()
                .is_some_and(|path| path.ends_with("/bin/Cargo.toml"))
                && artifact["target"]["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|kind| kind == "bin"))
                && artifact["profile"]["test"] != true
        })
        .flat_map(|artifact| artifact["filenames"].as_array().into_iter().flatten())
        .filter_map(|filename| filename.as_str())
        .filter(|filename| {
            std::path::Path::new(filename)
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("rmeta"))
        })
        .filter_map(|filename| {
            Some((
                velnor_ci::cache_prune::artifact_hash(filename)?.to_owned(),
                std::path::PathBuf::from(filename),
            ))
        })
        .collect()
}

pub(super) fn build_script(invocation: &Value) -> (Option<String>, Option<std::path::PathBuf>) {
    let hash = invocation["artifacts"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|artifact| {
            artifact["manifest_path"]
                .as_str()
                .is_some_and(|path| path.ends_with("/bin/Cargo.toml"))
                && artifact["target"]["kind"]
                    .as_array()
                    .is_some_and(|kinds| kinds.iter().any(|kind| kind == "custom-build"))
        })
        .flat_map(|artifact| artifact["filenames"].as_array().into_iter().flatten())
        .filter_map(Value::as_str)
        .find_map(velnor_ci::cache_prune::artifact_hash)
        .map(str::to_owned);
    let out_dir = invocation["build_scripts"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|script| {
            script["package_id"]
                .as_str()
                .is_some_and(|id| id.contains("/bin#"))
        })
        .and_then(|script| script["out_dir"].as_str())
        .map(std::path::PathBuf::from);
    (hash, out_dir)
}

fn add_outside_sibling(repo: &Repo) -> velnor_test_support::ScratchDir {
    let sibling = crate::support::fresh_dir("velnor-ci-outside", "sibling");
    fs::create_dir_all(sibling.join("src"))
        .unwrap_or_else(|error| unreachable!("cannot create sibling source directory: {error}"));
    fs::write(
        sibling.join("Cargo.toml"),
        "[package]\nname='sibling'\nversion='0.1.0'\nedition='2024'\n",
    )
    .unwrap_or_else(|error| unreachable!("cannot write sibling manifest: {error}"));
    fs::write(sibling.join("src/lib.rs"), "pub fn value() -> u8 { 0 }\n")
        .unwrap_or_else(|error| unreachable!("cannot write sibling source: {error}"));
    let manifest = repo.root().join("leaf/Cargo.toml");
    let mut text = fs::read_to_string(&manifest)
        .unwrap_or_else(|error| unreachable!("cannot read leaf manifest: {error}"));
    writeln!(
        text,
        "\n[dependencies]\nsibling = {{ path = '{}' }}",
        sibling.display()
    )
    .unwrap_or_else(|error| unreachable!("cannot append sibling dependency: {error}"));
    fs::write(&manifest, text)
        .unwrap_or_else(|error| unreachable!("cannot write leaf manifest: {error}"));
    let source = repo.root().join("leaf/src/lib.rs");
    fs::write(&source, "pub fn leaf() -> u8 { 1 + sibling::value() }\n")
        .unwrap_or_else(|error| unreachable!("cannot write leaf source: {error}"));
    let cargo = super::toolchain_binary("cargo");
    let mut command = Command::new(cargo);
    command
        .args(["generate-lockfile", "--offline"])
        .current_dir(repo.root())
        .env("CARGO_HOME", repo.root().join("cargo-home"));
    velnor_test_support::isolate_mise(&mut command, repo.root());
    let output = command
        .output()
        .unwrap_or_else(|error| unreachable!("cannot generate fixture lockfile: {error}"));
    velnor_test_support::assert_no_temporary_mise_links();
    super::success(&output);
    repo.git(&["add", "--all"]);
    sibling
}

fn cargo_command_with_config_change(repo: &Repo) {
    let bin = repo.root().join("wrapper-bin");
    fs::create_dir_all(&bin)
        .unwrap_or_else(|error| unreachable!("cannot create wrapper directory: {error}"));
    let wrapper = bin.join("cargo");
    fs::write(
        &wrapper,
        "#!/bin/sh\n\"$REAL_TOOLCHAIN_CARGO\" \"$@\"\nstatus=$?\nif [ \"$status\" -eq 0 ]; then printf '[net]\\noffline = true\\n[profile.test]\\nopt-level = 1\\n' > \"$CONFIG_ROOT/.cargo/config.toml\"; fi\nexit $status\n",
    )
    .unwrap_or_else(|error| unreachable!("cannot write cargo wrapper: {error}"));
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|error| unreachable!("cannot set cargo wrapper permissions: {error}"));
    for file in ["velnor-run.log", "velnor-invocations.jsonl"] {
        repo.write_unstaged(&format!("temp/{file}"), "");
    }
    let real_cargo = super::toolchain_binary("cargo");
    let rustc = super::toolchain_binary("rustc");
    let args = vec![
        wrapper
            .to_str()
            .unwrap_or_else(|| unreachable!("wrapper path is not UTF-8")),
        "check",
        "-p",
        "bin",
        "--locked",
        "--message-format=json-render-diagnostics",
    ];
    let target = repo.root().join("owned-target");
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .args(["run", "--"])
        .args(args)
        .current_dir(repo.root())
        .env_clear()
        .env(
            "PATH",
            std::env::var_os("PATH").unwrap_or_else(|| unreachable!("PATH is unset")),
        )
        .env("HOME", repo.root())
        .env("RUNNER_TEMP", repo.root().join("temp"))
        .env("GITHUB_OUTPUT", repo.root().join("outputs"))
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env("CARGO_TARGET_DIR", target)
        .env(RUSTUP_AUTO_INSTALL.0, RUSTUP_AUTO_INSTALL.1)
        .env("RUSTC", rustc)
        .env("REAL_TOOLCHAIN_CARGO", real_cargo)
        .env("CONFIG_ROOT", repo.root());
    super::fixture::job_environment(&mut command);
    velnor_test_support::isolate_mise(&mut command, repo.root());
    for key in ["RUSTUP_HOME", "RUSTUP_TOOLCHAIN"] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    let output = command
        .output()
        .unwrap_or_else(|error| unreachable!("cannot run configured cargo: {error}"));
    velnor_test_support::assert_no_temporary_mise_links();
    super::success(&output);
}
