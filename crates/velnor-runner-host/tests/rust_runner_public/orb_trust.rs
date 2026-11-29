// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use velnor_runner_host::{HostError, RustRunnerFailure, RustRunnerLauncher};

type Check = Result<(), Box<dyn Error>>;

const CHILD: &str = "VELNOR_ORB_TRUST_CHILD";

fn install_orb(directory: &Path, mode: u32) -> Result<PathBuf, Box<dyn Error>> {
    let marker = directory.join("ran");
    let orb = directory.join("orb");
    std::fs::write(
        &orb,
        format!("#!/bin/sh\necho ran > '{}'\nexit 1\n", marker.display()),
    )?;
    std::fs::set_permissions(&orb, std::fs::Permissions::from_mode(0o755))?;
    std::fs::set_permissions(directory, std::fs::Permissions::from_mode(mode))?;
    Ok(marker)
}

fn in_child(test: &str, search: &Path) -> Check {
    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env_remove("VELNOR_ORB")
        .env(CHILD, "1")
        .env("PATH", search)
        .output()?;
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

fn ensure_machine_with_unset_orb() -> Result<Option<HostError>, Box<dyn Error>> {
    let store = tempfile::tempdir()?;
    std::fs::set_permissions(store.path(), std::fs::Permissions::from_mode(0o700))?;
    let launcher = RustRunnerLauncher::new(
        PathBuf::from("orb"),
        store.path().to_path_buf(),
        store.path().join("host-runner"),
    );
    Ok(launcher.ensure_machine().err())
}

#[test]
fn an_orb_found_on_path_in_a_writable_directory_is_refused_by_the_launcher() -> Check {
    let name = "orb_trust::an_orb_found_on_path_in_a_writable_directory_is_refused_by_the_launcher";
    if std::env::var_os(CHILD).is_some() {
        let outcome = ensure_machine_with_unset_orb()?;
        assert_eq!(
            outcome,
            Some(HostError::RustRunner(RustRunnerFailure::OrbUnsafe))
        );
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let search = directory.path().canonicalize()?;
    let marker = install_orb(&search, 0o777)?;
    in_child(name, &search)?;
    assert!(!marker.exists(), "the planted orb was executed");
    Ok(())
}

#[test]
fn an_unset_orb_resolves_to_a_concrete_trusted_path() -> Check {
    let name = "orb_trust::an_unset_orb_resolves_to_a_concrete_trusted_path";
    if std::env::var_os(CHILD).is_some() {
        let outcome = ensure_machine_with_unset_orb()?;
        assert_ne!(
            outcome,
            Some(HostError::RustRunner(RustRunnerFailure::OrbUnsafe))
        );
        return Ok(());
    }
    let directory = tempfile::tempdir()?;
    let search = directory.path().canonicalize()?;
    let marker = install_orb(&search, 0o755)?;
    in_child(name, &search)?;
    assert!(marker.exists(), "the trusted orb was not executed");
    Ok(())
}
