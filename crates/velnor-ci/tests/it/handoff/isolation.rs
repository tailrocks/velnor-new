// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use super::fill_cargo_home;
use super::world::{TestResult, World, recipients, sha256, stderr, write};

#[test]
fn handoff_each_jobs_copy_holds_only_its_own_stage_and_its_own_assets() -> TestResult {
    let world = World::new("handoff-isolation");
    let sealer = world.job("sealer")?;
    let (a, b) = (world.job("test-a")?, world.job("test-b")?);
    world.keygen(&a)?;
    world.keygen(&b)?;
    let (cargo_a, cargo_b) = (sealer.dir.join("cargo-a"), sealer.dir.join("cargo-b"));
    fill_cargo_home(&cargo_a, "dep-a")?;
    fill_cargo_home(&cargo_b, "dep-b")?;
    for (key, cargo) in [("test-a", &cargo_a), ("test-b", &cargo_b)] {
        let staged = world.stage(&sealer, key, cargo)?;
        assert!(staged.status.success(), "{}", stderr(&staged));
    }
    write(&sealer.work().join("vendor/tool-a.bin"), b"asset of a")?;
    write(&sealer.work().join("vendor/tool-b.bin"), b"asset of b")?;
    let asset = |name: &str, bytes: &[u8]| format!("acme/lib,v1,{name},{},vendor", sha256(bytes));
    let (asset_a, asset_b) = (
        asset("tool-a.bin", b"asset of a"),
        asset("tool-b.bin", b"asset of b"),
    );
    let outcome = world.seal(
        &sealer,
        &recipients(&[
            ("test-a", "test-a", 30, &[0]),
            ("test-b", "test-b", 30, &[1]),
        ]),
        &["--asset", &asset_a, "--asset", &asset_b],
    )?;
    assert!(outcome.status.success(), "{}", stderr(&outcome));
    for (job, own, other, own_asset, other_asset, argument) in [
        (&a, "dep-a", "dep-b", "tool-a.bin", "tool-b.bin", &asset_a),
        (&b, "dep-b", "dep-a", "tool-b.bin", "tool-a.bin", &asset_b),
    ] {
        let opened = world.open(job, &job.name, &["--asset", argument])?;
        assert!(opened.status.success(), "{}", stderr(&opened));
        let cargo = job.cargo();
        assert!(cargo.join(format!("git/db/{own}/HEAD")).is_file());
        assert!(
            cargo
                .join(format!("registry/cache/idx/{own}-1.crate"))
                .is_file()
        );
        assert!(
            !cargo.join(format!("git/db/{other}")).exists(),
            "{other} leaked"
        );
        assert!(
            !cargo
                .join(format!("registry/cache/idx/{other}-1.crate"))
                .exists()
        );
        assert!(!cargo.join(format!("registry/src/idx/{other}-1")).exists());
        assert!(job.work().join("vendor").join(own_asset).is_file());
        assert!(!job.work().join("vendor").join(other_asset).exists());
        assert_eq!(fs::read_dir(job.work().join("vendor"))?.count(), 1);
    }
    Ok(())
}
