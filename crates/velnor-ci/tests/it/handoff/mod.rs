// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod derived;
mod hold;
mod isolation;
mod keys;
mod private_only;
mod queued;
mod refusals;
mod rerun;
mod roundtrip;
mod server;
mod stalled_upload;
mod waiting;
mod world;
mod zip64_refusals;
mod zip_refusals;

use std::fs;
use std::path::Path;

use world::{Job, TestResult, World, recipients, sha256, write};

pub(crate) const ASSET_BYTES: &[u8] = b"release asset bytes";

pub(crate) struct Fixture {
    pub(crate) world: World,
    pub(crate) sealer: Job,
    pub(crate) a: Job,
    pub(crate) public: [u8; 32],
    pub(crate) asset: String,
}

pub(crate) fn asset_argument(digest: &str) -> String {
    format!("acme/lib,v1,tool.bin,{digest},vendor")
}

fn incompressible(length: usize) -> Vec<u8> {
    let mut state = 0x9e37_79b9_u32;
    std::iter::repeat_with(|| {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        state.to_le_bytes()[0]
    })
    .take(length)
    .collect()
}

pub(crate) fn fill_cargo_home(cargo: &Path, name: &str) -> TestResult {
    let db = cargo.join(format!("git/db/{name}"));
    write(&db.join("HEAD"), b"ref: refs/heads/main\n")?;
    write(
        &db.join("objects/pack/big.pack"),
        &incompressible(100 * 1024),
    )?;
    fs::create_dir_all(db.join("refs/heads"))?;
    write(
        &cargo.join(format!("registry/index/idx/.cache/ab/{name}")),
        b"index entry",
    )?;
    write(
        &cargo.join(format!("registry/cache/idx/{name}-1.crate")),
        b"crate archive",
    )?;
    write(
        &cargo.join(format!("registry/src/idx/{name}-1/lib.rs")),
        b"pub fn f() {}",
    )?;
    Ok(())
}

pub(crate) fn fixture(name: &str) -> Result<Fixture, Box<dyn std::error::Error>> {
    let world = World::new(name);
    let sealer = world.job("sealer")?;
    let a = world.job("test-a")?;
    fill_cargo_home(&sealer.cargo(), "dep-1")?;
    write(&sealer.work().join("vendor/tool.bin"), ASSET_BYTES)?;
    let public = world.keygen(&a)?;
    let staged = world.stage(&sealer, "test-a", &sealer.cargo())?;
    assert!(staged.status.success(), "{staged:?}");
    Ok(Fixture {
        world,
        sealer,
        a,
        public,
        asset: asset_argument(&sha256(ASSET_BYTES)),
    })
}

impl Fixture {
    pub(crate) fn sealed(&self) -> TestResult {
        let output = self.world.seal(
            &self.sealer,
            &recipients(&[("test-a", "test-a", 30, &[0])]),
            &["--asset", &self.asset],
        )?;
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
    assert!(
        !job.cargo().join("registry").exists(),
        "the registry was written"
    );
    assert!(!job.work().join("vendor").exists(), "the asset was placed");
}
