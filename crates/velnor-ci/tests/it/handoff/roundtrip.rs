// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::world::{TestResult, World, recipients, stderr, write};
use super::{ASSET_BYTES, fixture};

#[test]
fn handoff_a_keygen_stage_seal_and_open_round_trip_moves_the_trees_and_the_asset() -> TestResult {
    let f = fixture("handoff-round-trip")?;
    f.sealed()?;
    assert!(f.world.server.has_artifact("velnor-sources-test-a-1"));
    assert!(
        f.sealer
            .dir
            .join("out/velnor-sources-test-a-1/sources.sealed")
            .is_file()
    );
    write(
        &f.a.cargo().join("git/db/restored/stale"),
        b"restored by the cache",
    )?;
    write(
        &f.a.cargo().join("registry/cache/idx/old-1.crate"),
        b"restored crate",
    )?;
    write(
        &f.a.cargo().join("registry/src/idx/old-1/lib.rs"),
        b"restored source",
    )?;
    write(
        &f.a.cargo().join("git/checkouts/dep-1-abc/.cargo-ok"),
        b"restored checkout",
    )?;
    let output = f.open_a()?;
    assert!(output.status.success(), "{}", stderr(&output));
    assert!(!f.a.temp().join("velnor-sources-key/private.key").exists());
    let cargo = f.a.cargo();
    let db = cargo.join("git/db");
    assert_eq!(fs::read(db.join("dep-1/HEAD"))?, b"ref: refs/heads/main\n");
    assert_eq!(
        fs::read(db.join("dep-1/objects/pack/big.pack"))?.len(),
        100 * 1024
    );
    assert!(db.join("dep-1/refs/heads").is_dir());
    assert!(
        !db.join("restored").exists(),
        "the restored database was replaced"
    );
    assert_eq!(
        fs::read(cargo.join("registry/index/idx/.cache/ab/dep-1"))?,
        b"index entry"
    );
    assert_eq!(
        fs::read(cargo.join("registry/cache/idx/dep-1-1.crate"))?,
        b"crate archive"
    );
    assert!(!cargo.join("registry/src").exists());
    assert!(!cargo.join("git/checkouts").exists());
    assert!(!cargo.join("registry/cache/idx/old-1.crate").exists());
    assert_eq!(fs::read(f.a.work().join("vendor/tool.bin"))?, ASSET_BYTES);
    let leftovers: Vec<_> = fs::read_dir(cargo.join("git"))?.flatten().collect();
    assert_eq!(leftovers.len(), 1);
    Ok(())
}

#[test]
fn handoff_an_empty_bundle_is_sealed_and_opens_with_nothing_extracted() -> TestResult {
    let world = World::new("handoff-empty");
    let sealer = world.job("sealer")?;
    let a = world.job("test-a")?;
    world.keygen(&a)?;
    let outcome = world.seal(&sealer, &recipients(&[("test-a", "test-a", 30, &[])]), &[])?;
    assert!(outcome.status.success(), "{}", stderr(&outcome));
    let opened = world.open(&a, "test-a", &[])?;
    assert!(opened.status.success(), "{}", stderr(&opened));
    assert!(!a.cargo().join("git").exists());
    assert!(!a.cargo().join("registry").exists());
    Ok(())
}

#[test]
fn handoff_a_symbolic_link_in_a_stage_makes_seal_fail_and_uploads_nothing() -> TestResult {
    let f = fixture("handoff-seal-link")?;
    let stage = f.sealer.temp().join("velnor-sources/test-a");
    std::os::unix::fs::symlink("/etc", stage.join("git/db/dep-1/escape"))?;
    let output = f.world.seal(
        &f.sealer,
        &recipients(&[("test-a", "test-a", 30, &[0])]),
        &["--asset", &f.asset],
    )?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("symbolic link"),
        "{}",
        stderr(&output)
    );
    assert!(!f.world.server.has_artifact("velnor-sources-test-a-1"));
    Ok(())
}

#[test]
fn handoff_a_stage_over_a_link_is_refused_by_stage_and_by_seal() -> TestResult {
    let f = fixture("handoff-stage-link")?;
    let again = f.world.stage(&f.sealer, "test-a", &f.sealer.cargo())?;
    assert!(!again.status.success());
    assert!(stderr(&again).contains("exists"), "{}", stderr(&again));
    std::os::unix::fs::symlink("/etc", f.sealer.cargo().join("git/db/dep-1/escape"))?;
    let refused = f.world.stage(&f.sealer, "test-b", &f.sealer.cargo())?;
    assert!(!refused.status.success());
    assert!(
        stderr(&refused).contains("symbolic link"),
        "{}",
        stderr(&refused)
    );
    assert!(!f.sealer.temp().join("velnor-sources/test-b").exists());
    let stage = f.sealer.temp().join("velnor-sources/test-a");
    fs::remove_dir_all(&stage)?;
    std::os::unix::fs::symlink(f.sealer.cargo(), &stage)?;
    let sealed = f.world.seal(
        &f.sealer,
        &recipients(&[("test-a", "test-a", 30, &[0])]),
        &["--asset", &f.asset],
    )?;
    assert!(!sealed.status.success());
    assert!(!f.world.server.has_artifact("velnor-sources-test-a-1"));
    Ok(())
}
