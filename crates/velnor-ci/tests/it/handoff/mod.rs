// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod refusals;
mod roundtrip;
mod server;
mod waiting;
mod world;

use std::fs;

use world::{Job, TestResult, World, sha256, write};

pub(crate) const ASSET_BYTES: &[u8] = b"release asset bytes";

pub(crate) struct Fixture {
    pub(crate) world: World,
    pub(crate) sealer: Job,
    pub(crate) a: Job,
    pub(crate) asset: String,
}

pub(crate) fn asset_argument(digest: &str) -> String {
    format!("acme/lib,v1,tool.bin,{digest},vendor")
}

pub(crate) fn fixture(name: &str) -> Result<Fixture, Box<dyn std::error::Error>> {
    let world = World::new(name);
    let sealer = world.job("sealer")?;
    let a = world.job("test-a")?;
    let db = sealer.cargo().join("git/db/dep-1");
    write(&db.join("HEAD"), b"ref: refs/heads/main\n")?;
    write(&db.join("objects/pack/big.pack"), &vec![7_u8; 100 * 1024])?;
    fs::create_dir_all(db.join("refs/heads"))?;
    write(&sealer.work().join("vendor/tool.bin"), ASSET_BYTES)?;
    world.keygen(&a)?;
    Ok(Fixture {
        world,
        sealer,
        a,
        asset: asset_argument(&sha256(ASSET_BYTES)),
    })
}

impl Fixture {
    pub(crate) fn sealed(&self) -> TestResult {
        let output = self
            .world
            .seal(&self.sealer, &["test-a=30"], &["--asset", &self.asset])?;
        assert!(output.status.success(), "{output:?}");
        Ok(())
    }

    pub(crate) fn open_a(&self) -> Result<std::process::Output, Box<dyn std::error::Error>> {
        self.world
            .open(&self.a, "test-a", &["--asset", &self.asset])
    }
}

pub(crate) fn assert_untouched(job: &Job) {
    assert!(!job.cargo().join("git").exists(), "git/db was written");
    assert!(!job.work().join("vendor").exists(), "the asset was placed");
}
