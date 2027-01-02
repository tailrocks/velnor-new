// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, ensure};

use crate::mise_server::{Reply, Server};
use crate::mise_world::{World, assert_failed};
use crate::native_setup_velnor_support::{
    PIN, SCRIPT, VERSION, archive, archive_with_type, digest_of, job, platform, populate_cas, seed,
};

#[test]
fn setup_velnor_rejects_a_download_whose_sha256_differs() -> Result<()> {
    let world = World::new()?;
    let (input, _) = platform();
    let bytes = archive(&[("velnor-ci", SCRIPT)])?;
    let actual = digest_of(&bytes);
    let expected = "e".repeat(64);
    let server = Server::serve(Reply::Body(bytes))?;
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &expected,
    )?;
    let seed_root = world.root.join("no-seed");
    let ran = world.run(
        &base,
        &[
            ("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy()),
            ("VELNOR_TEST_VELNOR_CI_BASE_URL", &server.base()),
        ],
    )?;
    ensure!(
        ran.lines().iter().any(|line| {
            line.contains("does not match the SHA-256") && line.contains(&expected)
        }),
        "{}",
        ran.stdout
    );
    ensure!(
        ran.lines().iter().any(|line| line.contains(&actual)),
        "{}",
        ran.stdout
    );
    assert_failed(&ran, "step 1 failed");
    let cas = world.store.join("tools/velnor-ci").join(&expected);
    ensure!(!cas.exists(), "an unverified download was published");
    ensure!(
        !ran.stdout.contains(&format!("velnor-ci {VERSION} ready")),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn setup_velnor_rejects_an_empty_or_non_regular_archive_member() -> Result<()> {
    let rows = [
        ("empty", archive(&[("velnor-ci", b"")])?),
        ("directory", archive_with_type(tar::EntryType::Directory)?),
        ("symlink", archive_with_type(tar::EntryType::Symlink)?),
    ];
    let (input, triple) = platform();
    for (label, bytes) in rows {
        let world = World::new()?;
        let digest = digest_of(&bytes);
        let seed_root = seed(&world, triple, &bytes)?;
        let base = job(
            &world,
            "example-org/example-gateway",
            PIN,
            Some(("version", VERSION)),
            input,
            &digest,
        )?;
        let ran = world.run(
            &base,
            &[("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy())],
        )?;
        let expected = format!(
            "::error title=setup-velnor::velnor-ci-{triple}.tar.gz does not hold velnor-ci as a non-empty regular file. velnor-ci was not installed"
        );
        ensure!(
            ran.has_line(&expected) && ran.has_line("job failed"),
            "{label}\n{}",
            ran.stdout
        );
        let cas = world.store.join("tools/velnor-ci").join(&digest);
        ensure!(!cas.exists(), "{label}: an invalid archive was published");
    }
    Ok(())
}

#[test]
fn setup_velnor_refuses_a_cas_entry_whose_binary_or_ready_marker_was_tampered() -> Result<()> {
    for corrupt in ["binary", "ready"] {
        let world = World::new()?;
        let digest = "a".repeat(64);
        let cas = populate_cas(&world, &digest)?;
        if corrupt == "binary" {
            let binary = cas.join("velnor-ci");
            std::fs::set_permissions(&binary, std::os::unix::fs::PermissionsExt::from_mode(0o755))?;
            std::fs::write(&binary, b"#!/bin/sh\necho tampered\n")?;
        } else {
            let ready = cas.join(".ready");
            std::fs::set_permissions(&ready, std::os::unix::fs::PermissionsExt::from_mode(0o644))?;
            std::fs::write(&ready, "b".repeat(64))?;
        }
        let (input, triple) = platform();
        let server = Server::serve(Reply::Status(404))?;
        let base = job(
            &world,
            "example-org/example-gateway",
            PIN,
            Some(("version", VERSION)),
            input,
            &digest,
        )?;
        let seed_root = world.root.join("no-seed");
        let ran = world.run(
            &base,
            &[
                ("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy()),
                ("VELNOR_TEST_VELNOR_CI_BASE_URL", &server.base()),
            ],
        )?;
        ensure!(
            ran.lines()
                .iter()
                .any(|line| line.contains(&format!("downloading velnor-ci-{triple}.tar.gz"))),
            "{corrupt}\n{}",
            ran.stdout
        );
        ensure!(
            !ran.stdout.contains(&format!("velnor-ci {VERSION} ready")),
            "{corrupt}\n{}",
            ran.stdout
        );
        assert_failed(&ran, "step 1 failed");
    }
    Ok(())
}

fn tampered_marker_cas(world: &World, digest: &str) -> Result<std::path::PathBuf> {
    let cas = populate_cas(world, digest)?;
    let marker = cas.join("archive.sha256");
    crate::native_setup_velnor_support::chmod(&marker, 0o644)?;
    std::fs::write(&marker, format!("{}\n", "f".repeat(64)))?;
    Ok(cas)
}

#[test]
fn setup_velnor_detects_a_tampered_archive_marker_and_downloads() -> Result<()> {
    let world = World::new()?;
    let (input, triple) = platform();
    let bytes = archive(&[("velnor-ci", SCRIPT)])?;
    let digest = digest_of(&bytes);
    tampered_marker_cas(&world, &digest)?;
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &digest,
    )?;
    let seed_root = world.root.join("no-seed");
    let missing = Server::serve(Reply::Status(404))?;
    let ran = world.run(
        &base,
        &[
            ("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy()),
            ("VELNOR_TEST_VELNOR_CI_BASE_URL", &missing.base()),
        ],
    )?;
    ensure!(
        ran.lines()
            .iter()
            .any(|line| line.contains(&format!("downloading velnor-ci-{triple}.tar.gz"))),
        "{}",
        ran.stdout
    );
    ensure!(
        !ran.stdout.contains(&format!("velnor-ci {VERSION} ready")),
        "{}",
        ran.stdout
    );
    assert_failed(&ran, "step 1 failed");

    let world = World::new()?;
    let cas = tampered_marker_cas(&world, &digest)?;
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &digest,
    )?;
    let server = Server::serve(Reply::Body(bytes))?;
    let scripted = crate::native_setup_velnor_support::with_script(
        &world,
        &base,
        "\"$VELNOR_CI_BIN/velnor-ci\"",
    )?;
    let ran = world.run(
        &scripted,
        &[
            ("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy()),
            ("VELNOR_TEST_VELNOR_CI_BASE_URL", &server.base()),
        ],
    )?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(ran.has_line("velnor-ci-ran"), "{}", ran.stdout);
    ensure!(
        !ran.has_line(&format!(
            "velnor: velnor-ci {VERSION} ready in {}",
            cas.display()
        )),
        "the tampered cas entry was activated\n{}",
        ran.stdout
    );
    ensure!(
        ran.lines().iter().any(|line| line.contains("Downloading ")
            && line.contains(&format!("velnor-ci-{triple}.tar.gz"))),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn setup_velnor_refuses_a_tools_store_of_another_owner_or_a_writable_store() -> Result<()> {
    let world = World::new()?;
    let digest = "a".repeat(64);
    populate_cas(&world, &digest)?;
    let declaration = world.trust_declaration();
    let (uid, anchor) = declaration.split_once(':').unwrap_or_default();
    let other = uid.parse::<u32>()? + 1;
    let (input, _) = platform();
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &digest,
    )?;
    let declared = format!("{other}:{anchor}");
    let seed_root = world.root.join("no-seed");
    let ran = world.run(
        &base,
        &[
            ("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy()),
            ("VELNOR_TEST_STORE_TRUST", &declared),
        ],
    )?;
    let expected = format!("is owned by uid {uid}; the tools store must be owned by uid {other}");
    ensure!(
        ran.stdout.contains(&expected) && ran.has_line("job failed"),
        "{expected}\n{}",
        ran.stdout
    );

    let mut world = World::new()?;
    world.store_mode =
        crate::mise_store::StoreMode::Loose(crate::mise_store::Ancestor::Tools, 0o757);
    populate_cas(&world, &digest)?;
    let base = job(
        &world,
        "example-org/example-gateway",
        PIN,
        Some(("version", VERSION)),
        input,
        &digest,
    )?;
    let ran = world.run(
        &base,
        &[("VELNOR_TEST_SEED_ROOT", &seed_root.to_string_lossy())],
    )?;
    ensure!(
        ran.stdout.contains("writable by its group or others") && ran.has_line("job failed"),
        "{}",
        ran.stdout
    );
    Ok(())
}
