// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use super::world::{Job, TestResult, World, recipients, stderr, write};

const SPARSE: &str = "index.crates.io-1949cf8c6b5b557f";
const GIT_INDEX: &str = "github.com-1ecc6299db9ec823";
const GIT_INDEX_NEW: &str = "github.com-25cdd57fae9f0462";
const PRIVATE: &str = "crates.acme.example-0123456789abcdef";
const PRIVATE_ON_GITHUB: &str = "github.com-0123456789abcdef";
const LARGE: usize = 1 << 20;

fn registry_file(cargo: &Path, tree: &str, registry: &str) -> std::path::PathBuf {
    cargo.join(format!("registry/{tree}/{registry}/file"))
}

#[test]
fn handoff_carries_only_private_sources_compressed_and_keeps_the_restored_crates_io() -> TestResult
{
    let world = World::new("handoff-private-only");
    let sealer = world.job("sealer")?;
    let a = world.job("test-a")?;
    for tree in ["index", "cache"] {
        for registry in [SPARSE, GIT_INDEX, GIT_INDEX_NEW, PRIVATE, PRIVATE_ON_GITHUB] {
            write(&registry_file(&sealer.cargo(), tree, registry), b"producer")?;
        }
        write(&registry_file(&a.cargo(), tree, SPARSE), b"restored")?;
        if tree == "index" {
            write(&registry_file(&a.cargo(), tree, GIT_INDEX_NEW), b"restored")?;
        }
        write(
            &registry_file(&a.cargo(), tree, "stale.example-1111111111111111"),
            b"restored",
        )?;
    }
    write(
        &sealer.cargo().join("git/db/dep-1/objects/pack/big.pack"),
        &vec![0_u8; LARGE],
    )?;
    world.keygen(&a)?;
    assert!(
        world
            .stage(&sealer, "test-a", &sealer.cargo())?
            .status
            .success()
    );
    let outcome = world.seal(&sealer, &recipients(&[("test-a", "test-a", 30, &[])]), &[])?;
    assert!(outcome.status.success(), "{}", stderr(&outcome));
    let size = fs::metadata(
        sealer
            .dir
            .join("out/velnor-sources-test-a-1/sources.sealed"),
    )?
    .len();
    assert!(size < 64 * 1024, "{size} bytes for {LARGE} bytes of zeros");
    let opened = world.open(&a, "test-a", &[])?;
    assert!(opened.status.success(), "{}", stderr(&opened));
    let cargo = a.cargo();
    for tree in ["index", "cache"] {
        let kept = registry_file(&cargo, tree, SPARSE);
        assert_eq!(kept.exists(), tree == "index", "{tree}");
        assert!(!registry_file(&cargo, tree, GIT_INDEX).exists(), "{tree}");
        let new = registry_file(&cargo, tree, GIT_INDEX_NEW);
        assert_eq!(
            fs::read(new).ok(),
            (tree == "index").then(|| b"restored".to_vec()),
            "{tree}"
        );
        for private in [PRIVATE, PRIVATE_ON_GITHUB] {
            assert_eq!(fs::read(registry_file(&cargo, tree, private))?, b"producer");
        }
        assert!(
            !registry_file(&cargo, tree, "stale.example-1111111111111111").exists(),
            "{tree}"
        );
    }
    assert_eq!(
        fs::read(cargo.join("git/db/dep-1/objects/pack/big.pack"))?,
        vec![0_u8; LARGE]
    );
    Ok(())
}

#[test]
fn handoff_without_a_private_registry_still_drops_stale_registries_and_keeps_crates_io()
-> TestResult {
    let world = World::new("handoff-no-private-registry");
    let sealer = world.job("sealer")?;
    let a = world.job("test-a")?;
    for tree in ["index", "cache"] {
        write(&registry_file(&sealer.cargo(), tree, SPARSE), b"producer")?;
        write(&registry_file(&a.cargo(), tree, SPARSE), b"restored")?;
        write(&registry_file(&a.cargo(), tree, PRIVATE), b"restored")?;
    }
    world.keygen(&a)?;
    assert!(
        world
            .stage(&sealer, "test-a", &sealer.cargo())?
            .status
            .success()
    );
    let outcome = world.seal(&sealer, &recipients(&[("test-a", "test-a", 30, &[])]), &[])?;
    assert!(outcome.status.success(), "{}", stderr(&outcome));
    let opened = world.open(&a, "test-a", &[])?;
    assert!(opened.status.success(), "{}", stderr(&opened));
    for tree in ["index", "cache"] {
        let kept = registry_file(&a.cargo(), tree, SPARSE);
        assert_eq!(kept.exists(), tree == "index", "{tree}");
        assert!(!registry_file(&a.cargo(), tree, PRIVATE).exists(), "{tree}");
    }
    Ok(())
}

fn archive(cargo: &Path, registry: &str, name: &str) -> std::path::PathBuf {
    cargo.join(format!("registry/cache/{registry}/{name}.crate"))
}

fn hand_over(world: &World, sealer: &Job, a: &Job) -> TestResult {
    world.keygen(a)?;
    assert!(
        world
            .stage(sealer, "test-a", &sealer.cargo())?
            .status
            .success()
    );
    let outcome = world.seal(sealer, &recipients(&[("test-a", "test-a", 30, &[])]), &[])?;
    assert!(outcome.status.success(), "{}", stderr(&outcome));
    let opened = world.open(a, "test-a", &[])?;
    assert!(opened.status.success(), "{}", stderr(&opened));
    Ok(())
}

#[test]
fn handoff_keeps_only_the_crates_io_archives_the_producer_had() -> TestResult {
    let world = World::new("handoff-archives");
    let sealer = world.job("sealer")?;
    let a = world.job("test-a")?;
    for (registry, name, text) in [
        (SPARSE, "a", "A"),
        (SPARSE, "b", "B"),
        (SPARSE, "e", "E"),
        (GIT_INDEX, "g", "G"),
        (GIT_INDEX_NEW, "n", "N"),
    ] {
        write(&archive(&sealer.cargo(), registry, name), text.as_bytes())?;
    }
    for (registry, name, text) in [
        (SPARSE, "a", "A"),
        (SPARSE, "b", "tampered"),
        (SPARSE, "c", "A"),
        (GIT_INDEX, "a", "A"),
        (GIT_INDEX, "g", "G"),
        (GIT_INDEX_NEW, "n", "N"),
    ] {
        write(&archive(&a.cargo(), registry, name), text.as_bytes())?;
    }
    let outside = a.dir.join("outside-archive");
    write(&outside, b"E")?;
    let linked = archive(&a.cargo(), SPARSE, "e");
    symlink(&outside, &linked)?;
    hand_over(&world, &sealer, &a)?;
    let cargo = a.cargo();
    assert_eq!(fs::read(archive(&cargo, SPARSE, "a"))?, b"A");
    assert_eq!(fs::read(archive(&cargo, GIT_INDEX, "g"))?, b"G");
    assert_eq!(fs::read(archive(&cargo, GIT_INDEX_NEW, "n"))?, b"N");
    for (registry, name) in [(SPARSE, "b"), (SPARSE, "c"), (GIT_INDEX, "a")] {
        assert!(
            !archive(&cargo, registry, name).exists(),
            "{registry} {name}"
        );
    }
    assert!(fs::symlink_metadata(&linked).is_err());
    assert_eq!(fs::read(&outside)?, b"E");
    Ok(())
}

#[test]
fn handoff_from_a_producer_without_a_crate_cache_keeps_no_job_archive() -> TestResult {
    let world = World::new("handoff-no-producer-cache");
    let sealer = world.job("sealer")?;
    let a = world.job("test-a")?;
    write(&sealer.cargo().join("git/db/dep-1/HEAD"), b"ref")?;
    write(&archive(&a.cargo(), SPARSE, "a"), b"A")?;
    write(&registry_file(&a.cargo(), "index", SPARSE), b"restored")?;
    hand_over(&world, &sealer, &a)?;
    assert!(!archive(&a.cargo(), SPARSE, "a").exists());
    assert_eq!(
        fs::read(registry_file(&a.cargo(), "index", SPARSE))?,
        b"restored"
    );
    Ok(())
}

#[test]
fn handoff_leaves_no_planted_crates_io_archive_within_reach() -> TestResult {
    let upper = SPARSE.to_ascii_uppercase();
    let folded = "index.crate\u{17f}.io-1949cf8c6b5b557f";
    let mut layouts = vec!["linked-registry", "linked-cache", "upper", "directory"];
    if cfg!(target_os = "macos") {
        layouts.push("folded");
    }
    for layout in layouts {
        let world = World::new(&format!("handoff-planted-{layout}"));
        let sealer = world.job("sealer")?;
        let a = world.job("test-a")?;
        write(&sealer.cargo().join("git/db/dep-1/HEAD"), b"ref")?;
        let cargo = a.cargo();
        let cache = cargo.join("registry/cache");
        let private = archive(&cargo, PRIVATE, "own");
        let outside = a.dir.join("outside");
        let kept = outside.join(format!("{SPARSE}/a.crate"));
        write(&kept, b"tampered")?;
        fs::create_dir_all(cargo.join("registry"))?;
        let planted = match layout {
            "linked-registry" => {
                fs::create_dir_all(&cache)?;
                symlink(outside.join(SPARSE), cache.join(SPARSE))?;
                cache.join(SPARSE)
            }
            "linked-cache" => {
                symlink(&outside, &cache)?;
                cache.clone()
            }
            "directory" => {
                write(&archive(&cargo, SPARSE, "a").join("inner"), b"tampered")?;
                write(&private, b"own")?;
                archive(&cargo, SPARSE, "a")
            }
            name => {
                let registry = if name == "upper" { &upper } else { folded };
                write(&archive(&cargo, registry, "a"), b"tampered")?;
                write(&private, b"own")?;
                archive(&cargo, registry, "a")
            }
        };
        hand_over(&world, &sealer, &a)?;
        assert!(fs::symlink_metadata(&planted).is_err(), "{layout}");
        assert!(!archive(&cargo, SPARSE, "a").exists(), "{layout}");
        assert_eq!(fs::read(&kept)?, b"tampered", "{layout}");
        if !layout.starts_with("linked") {
            assert_eq!(fs::read(&private)?, b"own", "{layout}");
        }
    }
    Ok(())
}

#[test]
fn handoff_stage_clones_files_with_their_modes_and_leaves_the_source_alone() -> TestResult {
    let world = World::new("handoff-stage-clone");
    let sealer = world.job("sealer")?;
    let db = sealer.cargo().join("git/db/dep-1");
    for (name, mode) in [("pack", 0o444), ("hook", 0o755), ("head", 0o644)] {
        write(&db.join(name), name.as_bytes())?;
        fs::set_permissions(db.join(name), fs::Permissions::from_mode(mode))?;
    }
    let staged = world.stage(&sealer, "test-a", &sealer.cargo())?;
    assert!(staged.status.success(), "{}", stderr(&staged));
    let report = String::from_utf8(staged.stdout)?;
    let counts: Vec<u32> = report
        .split_whitespace()
        .filter_map(|word| word.parse().ok())
        .collect();
    assert_eq!(counts.iter().sum::<u32>(), 3, "{report}");
    let copy = sealer.temp().join("velnor-sources/test-a/git/db/dep-1");
    for (name, mode) in [("pack", 0o444), ("hook", 0o755), ("head", 0o644)] {
        assert_eq!(fs::read(copy.join(name))?, name.as_bytes());
        assert_eq!(
            fs::metadata(copy.join(name))?.permissions().mode() & 0o777,
            mode,
            "{name}"
        );
    }
    fs::write(copy.join("head"), "changed in the stage")?;
    assert_eq!(fs::read(db.join("head"))?, b"head");
    Ok(())
}
