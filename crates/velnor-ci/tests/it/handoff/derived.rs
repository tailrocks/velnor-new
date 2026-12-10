// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::fixture;
use super::world::{TestResult, stderr, write};

#[test]
fn handoff_a_failed_open_leaves_the_restored_derived_trees_in_place() -> TestResult {
    let f = fixture("handoff-failed-open-keeps-derived")?;
    f.sealed()?;
    write(
        &f.a.cargo().join("registry/src/idx/old-1/lib.rs"),
        b"restored source",
    )?;
    write(
        &f.a.cargo().join("git/checkouts/dep-1-abc/.cargo-ok"),
        b"restored checkout",
    )?;
    write(
        &f.a.work().join("vendor"),
        b"a file where the asset folder goes",
    )?;
    let output = f.open_a()?;
    assert!(!output.status.success(), "{}", stderr(&output));
    assert!(f.a.cargo().join("registry/src/idx/old-1/lib.rs").is_file());
    assert!(
        f.a.cargo()
            .join("git/checkouts/dep-1-abc/.cargo-ok")
            .is_file()
    );
    assert!(!f.a.cargo().join("git/db").exists());
    Ok(())
}

fn discarded_copies(parent: &std::path::Path) -> Vec<std::path::PathBuf> {
    std::fs::read_dir(parent)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .is_some_and(|name| name.to_string_lossy().starts_with(".velnor-discarded-"))
        })
        .collect()
}

#[test]
fn handoff_a_restored_registry_src_that_cannot_be_deleted_is_moved_aside_and_open_succeeds()
-> TestResult {
    use std::os::unix::fs::PermissionsExt;
    let f = fixture("handoff-undeletable-src")?;
    f.sealed()?;
    let locked = f.a.cargo().join("registry/src/idx/locked");
    write(&locked.join("lib.rs"), b"restored source")?;
    std::fs::set_permissions(&locked, std::fs::Permissions::from_mode(0o000))?;
    write(
        &f.a.cargo().join("git/checkouts/dep-1-abc/.cargo-ok"),
        b"restored checkout",
    )?;
    let output = f.open_a()?;
    for path in discarded_copies(&f.a.cargo().join("registry")) {
        std::fs::set_permissions(
            path.join("idx/locked"),
            std::fs::Permissions::from_mode(0o755),
        )?;
    }
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!f.a.cargo().join("registry/src").exists());
    assert!(!f.a.cargo().join("git/checkouts").exists());
    assert!(f.a.cargo().join("git/db/dep-1/HEAD").is_file());
    assert!(
        f.a.cargo()
            .join("registry/cache/idx/dep-1-1.crate")
            .is_file()
    );
    Ok(())
}

#[test]
fn handoff_a_restored_registry_src_that_is_a_file_is_moved_aside_and_open_succeeds() -> TestResult {
    let f = fixture("handoff-file-src")?;
    f.sealed()?;
    write(&f.a.cargo().join("registry/src"), b"not a directory")?;
    let output = f.open_a()?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!f.a.cargo().join("registry/src").exists());
    assert!(
        f.a.cargo()
            .join("registry/cache/idx/dep-1-1.crate")
            .is_file()
    );
    Ok(())
}

#[test]
fn handoff_a_linked_git_directory_is_refused_and_nothing_behind_it_is_removed() -> TestResult {
    let f = fixture("handoff-linked-git")?;
    f.sealed()?;
    let elsewhere = f.a.dir.join("elsewhere");
    write(&elsewhere.join("checkouts/dep/.cargo-ok"), b"outside")?;
    std::fs::create_dir_all(f.a.cargo())?;
    std::os::unix::fs::symlink(&elsewhere, f.a.cargo().join("git"))?;
    let output = f.open_a()?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("git is a symbolic link or not a directory"),
        "{}",
        stderr(&output)
    );
    assert!(elsewhere.join("checkouts/dep/.cargo-ok").is_file());
    assert!(!f.a.work().join("vendor").exists());
    Ok(())
}

#[test]
fn handoff_the_sealed_download_outlasts_the_request_timeout_that_other_calls_get() -> TestResult {
    let f = fixture("handoff-slow-sealed-download")?;
    f.sealed()?;
    f.world
        .server
        .pace_downloads(std::time::Duration::from_millis(750), false);
    let mut command = f.world.base(&f.a);
    command
        .env("VELNOR_CI_TIMEOUT_DIVISOR", "20")
        .args(["sources", "open", "--from"])
        .arg(f.a.dir.join("from"))
        .args([
            "--public-key",
            &super::world::public_hex(super::world::SIGNING_SEED),
            "--job-key",
            "test-a",
            "--asset",
            &f.asset,
        ]);
    let output = super::world::run(&mut command)?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(f.a.cargo().join("git/db/dep-1/HEAD").is_file());
    Ok(())
}

#[test]
fn handoff_a_linked_registry_directory_is_refused_and_nothing_is_installed() -> TestResult {
    let f = fixture("handoff-linked-registry")?;
    f.sealed()?;
    let elsewhere = f.a.dir.join("elsewhere");
    std::fs::create_dir_all(elsewhere.join("cache"))?;
    std::fs::create_dir_all(f.a.cargo())?;
    std::os::unix::fs::symlink(&elsewhere, f.a.cargo().join("registry"))?;
    let output = f.open_a()?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("registry is a symbolic link or not a directory"),
        "{}",
        stderr(&output)
    );
    assert!(elsewhere.join("cache").read_dir()?.next().is_none());
    assert!(!f.a.cargo().join("git").exists());
    assert!(!f.a.work().join("vendor").exists());
    Ok(())
}

#[test]
fn handoff_a_download_that_stalls_mid_body_fails_on_the_read_budget_not_the_sealed_one()
-> TestResult {
    let f = fixture("handoff-stalled-sealed-download")?;
    f.sealed()?;
    f.world
        .server
        .pace_downloads(std::time::Duration::ZERO, true);
    let mut command = f.world.base(&f.a);
    command
        .env("VELNOR_CI_TIMEOUT_DIVISOR", "20")
        .args(["sources", "open", "--from"])
        .arg(f.a.dir.join("from"))
        .args([
            "--public-key",
            &super::world::public_hex(super::world::SIGNING_SEED),
            "--job-key",
            "test-a",
            "--asset",
            &f.asset,
        ]);
    let started = std::time::Instant::now();
    let output = super::world::run(&mut command)?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("failed after 3 attempts"),
        "{}",
        stderr(&output)
    );
    assert!(started.elapsed() < std::time::Duration::from_secs(45));
    assert!(!f.a.cargo().join("git").exists());
    Ok(())
}
