// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::world::{TestResult, World, stderr, write};
use super::{ASSET_BYTES, fixture};

#[test]
fn handoff_a_keygen_seal_and_open_round_trip_moves_the_git_db_and_the_asset() -> TestResult {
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
    let output = f.open_a()?;
    assert!(output.status.success(), "{}", stderr(&output));
    let db = f.a.cargo().join("git/db");
    assert_eq!(fs::read(db.join("dep-1/HEAD"))?, b"ref: refs/heads/main\n");
    assert_eq!(
        fs::read(db.join("dep-1/objects/pack/big.pack"))?.len(),
        100 * 1024
    );
    assert!(db.join("dep-1/refs/heads").is_dir());
    assert!(
        !db.join("restored").exists(),
        "the restored database was merged, not replaced"
    );
    assert_eq!(fs::read(f.a.work().join("vendor/tool.bin"))?, ASSET_BYTES);
    let leftovers: Vec<_> = fs::read_dir(f.a.cargo().join("git"))?.flatten().collect();
    assert_eq!(leftovers.len(), 1);
    Ok(())
}

#[test]
fn handoff_an_empty_bundle_is_sealed_and_opens_with_nothing_extracted() -> TestResult {
    let world = World::new("handoff-empty");
    let sealer = world.job("sealer")?;
    let a = world.job("test-a")?;
    world.keygen(&a)?;
    let outcome = world.seal(&sealer, &["test-a=30"], &[])?;
    assert!(outcome.status.success(), "{}", stderr(&outcome));
    let opened = world.open(&a, "test-a", &[])?;
    assert!(opened.status.success(), "{}", stderr(&opened));
    assert!(!a.cargo().join("git").exists());
    Ok(())
}

#[test]
fn handoff_a_symbolic_link_under_git_db_makes_seal_fail_and_uploads_nothing() -> TestResult {
    let f = fixture("handoff-seal-link")?;
    std::os::unix::fs::symlink("/etc", f.sealer.cargo().join("git/db/dep-1/escape"))?;
    let output = f
        .world
        .seal(&f.sealer, &["test-a=30"], &["--asset", &f.asset])?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("symbolic link"),
        "{}",
        stderr(&output)
    );
    assert!(!f.world.server.has_artifact("velnor-sources-test-a-1"));
    Ok(())
}
