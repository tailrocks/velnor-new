// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::ffi::OsStr;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

use velnor_runner_host::{HostError, RustRunnerFailure, RustRunnerLauncher};

type Check = Result<(), Box<dyn Error>>;

const CHILD: &str = "VELNOR_ORB_TRUST_CHILD";

#[cfg(target_os = "linux")]
const UNPRIVILEGED: u32 = 65534;

fn install_orb(directory: &Path, mode: u32) -> Result<PathBuf, Box<dyn Error>> {
    install_orb_with_mode(directory, mode, 0o755)
}

fn install_orb_with_mode(
    directory: &Path,
    directory_mode: u32,
    file_mode: u32,
) -> Result<PathBuf, Box<dyn Error>> {
    let marker = directory.join("ran");
    let orb = directory.join("orb");
    std::fs::write(
        &orb,
        format!("#!/bin/sh\necho ran > '{}'\nexit 1\n", marker.display()),
    )?;
    std::fs::set_permissions(&orb, std::fs::Permissions::from_mode(file_mode))?;
    std::fs::set_permissions(directory, std::fs::Permissions::from_mode(directory_mode))?;
    Ok(marker)
}

fn in_child(test: &str, search: &OsStr) -> Check {
    child(test, "orb", Some(search), None)
}

fn child(test: &str, orb: &str, search: Option<&OsStr>, cwd: Option<&Path>) -> Check {
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["--exact", test, "--nocapture", "--test-threads=1"])
        .env_remove("VELNOR_ORB")
        .env(CHILD, orb);
    match search {
        Some(search) => command.env("PATH", search),
        None => command.env_remove("PATH"),
    };
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let output = command.output()?;
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(())
}

fn launcher_for(orb: PathBuf) -> Result<(RustRunnerLauncher, tempfile::TempDir), Box<dyn Error>> {
    let store = tempfile::tempdir()?;
    std::fs::set_permissions(store.path(), std::fs::Permissions::from_mode(0o700))?;
    let launcher = RustRunnerLauncher::new(
        orb,
        store.path().to_path_buf(),
        store.path().join("host-runner"),
    );
    Ok((launcher, store))
}

fn ensure_machine_with_unset_orb() -> Result<Option<HostError>, Box<dyn Error>> {
    let name = std::env::var(CHILD)?;
    let (launcher, _store) = launcher_for(PathBuf::from(name))?;
    Ok(launcher.ensure_machine().err())
}

const UNSAFE: Option<HostError> = Some(HostError::RustRunner(RustRunnerFailure::OrbUnsafe));

fn canonical_directory() -> Result<(tempfile::TempDir, PathBuf), Box<dyn Error>> {
    let directory = tempfile::tempdir()?;
    let path = directory.path().canonicalize()?;
    Ok((directory, path))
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
    in_child(name, search.as_os_str())?;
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
    in_child(name, search.as_os_str())?;
    assert!(marker.exists(), "the trusted orb was not executed");
    Ok(())
}

#[test]
fn an_orb_this_user_cannot_execute_is_skipped_for_the_next_path_entry() -> Check {
    let name = "orb_trust::an_orb_this_user_cannot_execute_is_skipped_for_the_next_path_entry";
    if std::env::var_os(CHILD).is_some() {
        #[cfg(target_os = "linux")]
        if rustix::process::geteuid().as_raw() == 0 {
            rustix::thread::set_thread_res_uid(
                rustix::process::Uid::ROOT,
                rustix::process::Uid::from_raw(UNPRIVILEGED),
                rustix::process::Uid::ROOT,
            )?;
        }
        let outcome = ensure_machine_with_unset_orb()?;
        assert_ne!(
            outcome,
            Some(HostError::RustRunner(RustRunnerFailure::OrbUnsafe))
        );
        return Ok(());
    }
    #[cfg(not(target_os = "linux"))]
    if rustix::process::geteuid().as_raw() == 0 {
        eprintln!(
            "skipped: root can execute a mode 0o001 file, so this row needs an unprivileged user"
        );
        return Ok(());
    }
    let (first, second) = (tempfile::tempdir()?, tempfile::tempdir()?);
    let (first, second) = (first.path().canonicalize()?, second.path().canonicalize()?);
    let skipped = install_orb_with_mode(&first, 0o755, 0o001)?;
    let used = install_orb(&second, 0o755)?;
    #[cfg(target_os = "linux")]
    if rustix::process::geteuid().as_raw() == 0 {
        for path in [
            &first,
            &second,
            &skipped.with_file_name("orb"),
            &used.with_file_name("orb"),
        ] {
            std::os::unix::fs::chown(path, Some(UNPRIVILEGED), Some(UNPRIVILEGED))?;
        }
    }
    let search = std::env::join_paths([&first, &second])?;
    in_child(name, &search)?;
    assert!(!skipped.exists(), "the orb this user cannot execute ran");
    assert!(
        used.exists(),
        "the next executable orb on PATH was not used"
    );
    Ok(())
}

#[test]
fn a_symlinked_orb_in_an_untrusted_directory_is_refused_even_when_its_target_is_trusted() -> Check {
    let name = "orb_trust::a_symlinked_orb_in_an_untrusted_directory_is_refused_even_when_its_target_is_trusted";
    if std::env::var_os(CHILD).is_some() {
        let outcome = ensure_machine_with_unset_orb()?;
        assert_eq!(
            outcome,
            Some(HostError::RustRunner(RustRunnerFailure::OrbUnsafe))
        );
        return Ok(());
    }
    let (trusted, untrusted) = (tempfile::tempdir()?, tempfile::tempdir()?);
    let (trusted, untrusted) = (
        trusted.path().canonicalize()?,
        untrusted.path().canonicalize()?,
    );
    let marker = install_orb(&trusted, 0o755)?;
    std::fs::set_permissions(&untrusted, std::fs::Permissions::from_mode(0o777))?;
    std::os::unix::fs::symlink(trusted.join("orb"), untrusted.join("orb"))?;
    in_child(name, untrusted.as_os_str())?;
    assert!(
        !marker.exists(),
        "the trusted target behind the planted symlink was executed"
    );
    Ok(())
}

#[test]
fn an_explicit_orb_in_a_writable_directory_is_refused() -> Check {
    let (_guard, directory) = canonical_directory()?;
    let marker = install_orb(&directory, 0o777)?;
    let (launcher, _store) = launcher_for(directory.join("orb"))?;
    assert_eq!(launcher.ensure_machine().err(), UNSAFE);
    assert!(!marker.exists(), "the planted orb was executed");
    Ok(())
}

#[test]
fn a_group_writable_directory_holding_the_orb_is_refused() -> Check {
    let (_guard, directory) = canonical_directory()?;
    if std::fs::metadata(&directory)?.gid() == 80 {
        eprintln!("skipped: the directory group is the admin group, which the policy admits");
        return Ok(());
    }
    let marker = install_orb(&directory, 0o775)?;
    let (launcher, _store) = launcher_for(directory.join("orb"))?;
    assert_eq!(launcher.ensure_machine().err(), UNSAFE);
    assert!(
        !marker.exists(),
        "the orb in a group-writable directory was executed"
    );
    Ok(())
}

#[test]
fn a_safe_orb_below_a_writable_ancestor_is_refused() -> Check {
    let (_guard, outer) = canonical_directory()?;
    let inner = outer.join("inner");
    std::fs::create_dir(&inner)?;
    let marker = install_orb(&inner, 0o755)?;
    std::fs::set_permissions(&outer, std::fs::Permissions::from_mode(0o777))?;
    let (launcher, _store) = launcher_for(inner.join("orb"))?;
    assert_eq!(launcher.ensure_machine().err(), UNSAFE);
    assert!(
        !marker.exists(),
        "the orb below a writable ancestor was executed"
    );
    Ok(())
}

#[test]
fn a_relative_or_missing_search_path_never_finds_an_orb() -> Check {
    let name = "orb_trust::a_relative_or_missing_search_path_never_finds_an_orb";
    if std::env::var_os(CHILD).is_some() {
        assert_eq!(ensure_machine_with_unset_orb()?, UNSAFE);
        return Ok(());
    }
    let rows: [(&str, Option<&str>); 5] = [
        ("./orb", None),
        ("orb", Some(".")),
        ("orb", Some("")),
        ("orb", Some(":")),
        ("orb", None),
    ];
    for (orb, search) in rows {
        let (_guard, directory) = canonical_directory()?;
        let marker = install_orb(&directory, 0o755)?;
        child(name, orb, search.map(OsStr::new), Some(&directory))?;
        assert!(
            !marker.exists(),
            "the orb in the working directory ran for {orb:?} with PATH {search:?}"
        );
    }
    Ok(())
}

#[test]
fn every_launcher_entry_point_refuses_an_untrusted_orb() -> Check {
    let (_guard, directory) = canonical_directory()?;
    let marker = install_orb(&directory, 0o777)?;
    let (launcher, _store) = launcher_for(directory.join("orb"))?;
    assert_eq!(launcher.ensure_machine().err(), UNSAFE, "ensure_machine");
    assert_eq!(launcher.list_processes().err(), UNSAFE, "list_processes");
    assert_eq!(
        launcher.kill_processes(&[1]).err(),
        UNSAFE,
        "kill_processes"
    );
    assert_eq!(launcher.sweep().err(), UNSAFE, "sweep");
    assert!(!marker.exists(), "the planted orb was executed");
    Ok(())
}
