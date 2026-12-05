// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, git};
use crate::native_checkout_env::wrapper_env;
use crate::native_checkout_repair::assert_workspace_intact;

fn pack_of(mirror: &Path) -> Result<PathBuf> {
    for entry in std::fs::read_dir(mirror.join("objects/pack"))? {
        let path = entry?.path();
        if path
            .extension()
            .is_some_and(|extension| extension == "pack")
        {
            return Ok(path);
        }
    }
    anyhow::bail!("no pack in {}", mirror.display())
}

struct Damaged {
    id: String,
    pack: String,
}

fn corrupt_packed(mirror: &Path, spec: &str) -> Result<Damaged> {
    git(mirror, &["repack", "-adq"])?;
    git(mirror, &["prune-packed"])?;
    let id = git(mirror, &["rev-parse", spec])?;
    let pack = pack_of(mirror)?;
    let listing = git(mirror, &["verify-pack", "-v", &pack.to_string_lossy()])?;
    let offset: u64 = listing
        .lines()
        .find(|line| line.starts_with(&id))
        .and_then(|line| line.split_whitespace().nth(4))
        .context("the object's offset in the pack")?
        .parse()?;
    std::fs::set_permissions(&pack, std::fs::Permissions::from_mode(0o644))?;
    let mut file = std::fs::OpenOptions::new().write(true).open(&pack)?;
    file.seek(SeekFrom::Start(offset + 3))?;
    file.write_all(&[0xff; 4])?;
    let pack = pack
        .file_name()
        .context("the pack name")?
        .to_string_lossy()
        .into_owned();
    Ok(Damaged { id, pack })
}

fn warm(rig: &Rig, sha: &str) -> Result<Scratch> {
    let live = Scratch::new()?;
    let ran = rig.run("checkout_depth1", sha, &live)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    Ok(live)
}

fn pack_dir(mirror: &Path) -> Result<BTreeMap<String, Vec<u8>>> {
    let mut files = BTreeMap::new();
    for entry in std::fs::read_dir(mirror.join("objects/pack"))? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        files.insert(name, std::fs::read(entry.path())?);
    }
    Ok(files)
}

fn assert_checked_out(workspace: &Path, sha: &str, file: &str, expected: &[u8]) -> Result<()> {
    assert_eq!(git(workspace, &["rev-parse", "HEAD"])?, sha);
    assert_eq!(std::fs::read(workspace.join(file))?, expected);
    Ok(())
}

fn repairs_with_a_loose_copy(
    rig: &Rig,
    live: &Scratch,
    sha: &str,
    spec: &str,
    file: &str,
    expected: &[u8],
) -> Result<()> {
    let mirror = rig.mirror();
    let damaged = corrupt_packed(&mirror, spec)?;
    assert_eq!(
        damaged.id,
        git(&rig.root.join("work"), &["rev-parse", spec])?
    );
    let before = pack_dir(&mirror)?;
    assert!(
        before.contains_key(&damaged.pack),
        "the damaged pack is listed"
    );
    for _ in 0..2 {
        let scratch = Scratch::new()?;
        let ran = rig.run("checkout_depth1", sha, &scratch)?;
        assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
        assert_checked_out(&scratch.workspace(), sha, file, expected)?;
    }
    let after = pack_dir(&mirror)?;
    for (name, bytes) in &before {
        assert_eq!(
            after.get(name),
            Some(bytes),
            "{name} changed or went missing"
        );
    }
    for name in after.keys() {
        assert!(!name.starts_with("tmp_"), "{name} leaked");
    }
    let loose = mirror
        .join("objects")
        .join(&damaged.id[..2])
        .join(&damaged.id[2..]);
    assert!(loose.is_file(), "no loose copy at {}", loose.display());
    git(
        &mirror,
        &["rev-list", "--objects", "--verify-objects", "--quiet", sha],
    )?;
    assert_workspace_intact(live)?;
    git(&live.workspace(), &["cat-file", "-p", &damaged.id])?;
    assert_checked_out(&live.workspace(), sha, file, expected)
}

#[test]
fn a_corrupt_packed_blob_is_repaired_with_a_loose_copy() -> Result<()> {
    let rig = Rig::new()?;
    let live = warm(&rig, &rig.head)?;
    let spec = format!("{}:second", rig.head);
    repairs_with_a_loose_copy(&rig, &live, &rig.head, &spec, "second", b"second")
}

#[test]
fn a_corrupt_packed_tree_is_repaired_with_a_loose_copy() -> Result<()> {
    let rig = Rig::new()?;
    let live = warm(&rig, &rig.head)?;
    let spec = format!("{}^{{tree}}", rig.head);
    repairs_with_a_loose_copy(&rig, &live, &rig.head, &spec, "second", b"second")
}

#[test]
fn a_corrupt_packed_binary_blob_is_repaired_byte_for_byte() -> Result<()> {
    let rig = Rig::new()?;
    let work = rig.root.join("work");
    let bytes: Vec<u8> = (0..=255u8).chain(0..=255u8).collect();
    std::fs::write(work.join("blob.bin"), &bytes)?;
    git(&work, &["add", "blob.bin"])?;
    git(&work, &["commit", "-q", "-m", "blob.bin"])?;
    let sha = git(&work, &["rev-parse", "HEAD"])?;
    let upstream = rig.root.join("up/tailrocks/velnor-new.git");
    git(&work, &["push", "-q", &upstream.to_string_lossy(), "main"])?;
    let live = warm(&rig, &sha)?;
    assert_checked_out(&live.workspace(), &sha, "blob.bin", &bytes)?;
    let spec = format!("{sha}:blob.bin");
    repairs_with_a_loose_copy(&rig, &live, &sha, &spec, "blob.bin", &bytes)
}

#[test]
fn a_failed_fetch_leaves_no_partial_packs_behind() -> Result<()> {
    let rig = Rig::new()?;
    let packs = rig.mirror().join("objects/pack");
    let keep = packs.join("keep-me");
    wrapper_env(
        &rig.root,
        &format!(
            "case \" $* \" in *\" fetch \"*) : > '{p}/tmp_pack_leaked'; : > '{p}/tmp_idx_leaked'; : > '{k}';; esac\n",
            p = packs.display(),
            k = keep.display()
        ),
    )?;
    let ran = rig.run("checkout_depth1", &"a".repeat(40), &Scratch::new()?)?;
    assert_eq!(ran.code, Some(1), "{}\n{}", ran.stdout, ran.stderr);
    assert!(keep.exists());
    for name in ["tmp_pack_leaked", "tmp_idx_leaked"] {
        assert!(!packs.join(name).exists(), "{name} leaked");
    }
    Ok(())
}
