// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::fixture;
use super::refusals::{crafted, entry, signed_for_a};
use super::world::{TestResult, stderr, write};

#[test]
fn handoff_a_bundle_from_an_older_producer_with_registry_src_opens_without_installing_it()
-> TestResult {
    let f = fixture("handoff-older-producer")?;
    f.sealed()?;
    let older = crafted(&f, |builder| {
        entry(builder, b"git/db/dep-1/HEAD", tar::EntryType::Regular, None);
        entry(
            builder,
            b"registry/src/idx/dep-1-1/lib.rs",
            tar::EntryType::Regular,
            None,
        );
    })?;
    f.world
        .server
        .put_artifact("velnor-sources-test-a-1", signed_for_a(&older));
    let output = f.world.open(&f.a, "test-a", &[])?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(f.a.cargo().join("git/db/dep-1/HEAD").is_file());
    assert!(!f.a.cargo().join("registry/src").exists());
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
