// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::io::Repo;
use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use velnor_ci::setup::RUSTUP_AUTO_INSTALL;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[test]
fn successful_locked_check_records_proof_only_when_supported_config_is_stable() -> TestResult {
    for mutate in [false, true] {
        let repo = fixture(mutate)?;
        let home = repo.root().join("cargo-home");
        fs::create_dir_all(&home)?;
        let bin = repo.root().join("wrapper-bin");
        fs::create_dir_all(&bin)?;
        let wrapper = bin.join("cargo");
        fs::write(
            &wrapper,
            "#!/bin/sh\n\"$REAL_TOOLCHAIN_CARGO\" \"$@\"\nstatus=$?\nif [ $status -eq 0 ] && [ \"$PROVENANCE_MUTATE\" = 1 ]; then printf '[net]\\noffline = true\\n[profile.dev]\\nopt-level = 1\\n' > \"$PROVENANCE_ROOT/.cargo/config.toml\"; fi\nexit $status\n",
        )?;
        fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755))?;
        let path = format!("{}:{}", bin.display(), std::env::var("PATH")?);
        let real_cargo = toolchain_binary("cargo")?;
        let rustc = toolchain_binary("rustc")?;
        let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
        command
            .args(["run", "--", "cargo", "check", "-p", "demo", "--locked"])
            .current_dir(repo.root())
            .env_clear()
            .env("PATH", path)
            .env("HOME", repo.root())
            .env("RUNNER_TEMP", repo.root())
            .env("CARGO_HOME", home)
            .env(RUSTUP_AUTO_INSTALL.0, RUSTUP_AUTO_INSTALL.1)
            .env("REAL_TOOLCHAIN_CARGO", real_cargo)
            .env("RUSTC", rustc)
            .env("PROVENANCE_ROOT", repo.root())
            .env("PROVENANCE_MUTATE", if mutate { "1" } else { "0" });
        if let Ok(toolchain) = std::env::var("RUSTUP_TOOLCHAIN") {
            command.env("RUSTUP_TOOLCHAIN", toolchain);
        }
        if let Ok(home) = std::env::var("RUSTUP_HOME") {
            command.env("RUSTUP_HOME", home);
        }
        velnor_test_support::isolate_mise(&mut command, repo.root());
        let output = command.output()?;
        velnor_test_support::assert_no_temporary_mise_links();
        assert!(output.status.success(), "velnor-ci run failed");
        let config = fs::read_to_string(repo.root().join(".cargo/config.toml"))?;
        let opt_level = if mutate {
            "opt-level = 1"
        } else {
            "opt-level = 0"
        };
        assert!(
            config.lines().any(|line| line == opt_level),
            "fixture config has the wrong optimization level"
        );
        let line = fs::read_to_string(repo.root().join("velnor-invocations.jsonl"))?;
        let invocation: Value = serde_json::from_str(line.trim())?;
        assert_eq!(invocation["capture_complete"], true);
        if mutate {
            assert!(
                invocation.get("provenance").is_none(),
                "changed config produced provenance"
            );
        } else {
            let proof = &invocation["provenance"];
            assert!(
                proof.is_object(),
                "stable config did not produce provenance"
            );
            assert_eq!(proof["schema"].as_u64(), Some(3));
            assert!(proof["digest"].as_str().is_some());
        }
    }
    Ok(())
}

pub(super) fn toolchain_binary(name: &str) -> TestResult<String> {
    let output = Command::new("rustup").args(["which", name]).output()?;
    assert!(
        output.status.success(),
        "could not resolve pinned {name} from rustup"
    );
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn fixture(mutate: bool) -> TestResult<Repo> {
    let repo = Repo::new(if mutate {
        "provenance-config-change"
    } else {
        "provenance-stable"
    });
    repo.write_all(&[
        (
            "Cargo.toml",
            "[package]\nname='demo'\nversion='0.1.0'\nedition='2024'\n",
        ),
        ("src/main.rs", "fn main() {}\n"),
        (
            "Cargo.lock",
            "version = 4\n[[package]]\nname = 'demo'\nversion = '0.1.0'\n",
        ),
        (
            ".cargo/config.toml",
            "[net]\noffline = true\n[profile.dev]\nopt-level = 0\n",
        ),
    ]);
    super::metadata_inputs(&repo)?;
    velnor_gen::io::write_metadata(repo.root())?;
    repo.git(&["add", "--all"]);
    let checkout = velnor_gen::io::read_recorded_checkout(repo.root())?;
    let metadata = checkout
        .view
        .rust_metadata
        .values()
        .next()
        .ok_or("metadata missing")?;
    let package = metadata
        .members
        .iter()
        .find(|package| package.name.as_str() == "demo")
        .ok_or("binary package missing")?;
    let lock = checkout
        .view
        .files
        .get(&velnor_model::RepoPath::from_static("Cargo.lock"))
        .ok_or("lock missing")?;
    let lock = std::str::from_utf8(lock)?;
    assert!(
        velnor_rust::prove_local_dependency_closure(lock, &package.manifest, &metadata.members)
            .is_some()
    );
    Ok(repo)
}
