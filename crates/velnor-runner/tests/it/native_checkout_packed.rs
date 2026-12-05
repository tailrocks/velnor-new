// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::{Seek, SeekFrom, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use anyhow::{Context, Result};

use crate::exec_support::Scratch;
use crate::native_checkout::{Rig, git};
use crate::native_checkout_env::wrapper_env;
use crate::native_checkout_repair::assert_workspace_intact;

pub(crate) struct Damaged {
    pub(crate) id: String,
    pub(crate) packs: Vec<String>,
}

fn copies_of(mirror: &Path, id: &str) -> Result<Vec<(PathBuf, u64)>> {
    let mut found = Vec::new();
    for entry in std::fs::read_dir(mirror.join("objects/pack"))? {
        let index = entry?.path();
        if index.extension().is_none_or(|extension| extension != "idx") {
            continue;
        }
        let shown = Command::new("git")
            .arg("-C")
            .arg(mirror)
            .arg("show-index")
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .stdin(std::fs::File::open(&index)?)
            .output()
            .context("run git show-index")?;
        for line in String::from_utf8_lossy(&shown.stdout).lines() {
            let mut words = line.split_whitespace();
            let offset = words.next().context("the offset")?;
            if words.next() == Some(id) {
                found.push((index.with_extension("pack"), offset.parse()?));
            }
        }
    }
    Ok(found)
}

pub(crate) fn damage_packed(mirror: &Path, spec: &str, delta: u64) -> Result<Damaged> {
    let id = git(mirror, &["rev-parse", spec])?;
    let copies = copies_of(mirror, &id)?;
    anyhow::ensure!(!copies.is_empty(), "{id} is in no pack");
    let mut packs = Vec::new();
    for (pack, offset) in copies {
        std::fs::set_permissions(&pack, std::fs::Permissions::from_mode(0o644))?;
        let mut file = std::fs::OpenOptions::new().write(true).open(&pack)?;
        file.seek(SeekFrom::Start(offset + delta))?;
        file.write_all(&[0xff; 4])?;
        let name = pack.file_name().context("the pack name")?;
        packs.push(name.to_string_lossy().into_owned());
    }
    Ok(Damaged { id, packs })
}

pub(crate) fn corrupt_packed(mirror: &Path, spec: &str, delta: u64) -> Result<Damaged> {
    git(mirror, &["repack", "-adq"])?;
    git(mirror, &["prune-packed"])?;
    damage_packed(mirror, spec, delta)
}

pub(crate) fn commit_binary(rig: &Rig) -> Result<(String, Vec<u8>)> {
    let work = rig.root.join("work");
    let bytes: Vec<u8> = (0..=255u8).chain(0..=255u8).collect();
    std::fs::write(work.join("blob.bin"), &bytes)?;
    git(&work, &["add", "blob.bin"])?;
    git(&work, &["commit", "-q", "-m", "blob.bin"])?;
    let sha = git(&work, &["rev-parse", "HEAD"])?;
    let upstream = rig.root.join("up/tailrocks/velnor-new.git");
    git(&work, &["push", "-q", &upstream.to_string_lossy(), "main"])?;
    Ok((sha, bytes))
}

pub(crate) fn warm(rig: &Rig, sha: &str) -> Result<Scratch> {
    let live = Scratch::new()?;
    let ran = rig.run("checkout_depth1", sha, &live)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    Ok(live)
}

pub(crate) fn run_checked_out(rig: &Rig, sha: &str, file: &str, expected: &[u8]) -> Result<()> {
    let scratch = Scratch::new()?;
    let ran = rig.run("checkout_depth1", sha, &scratch)?;
    assert_eq!(ran.code, Some(0), "{}\n{}", ran.stdout, ran.stderr);
    assert_checked_out(&scratch.workspace(), sha, file, expected)
}

pub(crate) fn loose_of(mirror: &Path, id: &str) -> PathBuf {
    mirror.join("objects").join(&id[..2]).join(&id[2..])
}

pub(crate) fn assert_mirror_verifies(mirror: &Path, sha: &str) -> Result<()> {
    git(
        mirror,
        &["rev-list", "--objects", "--verify-objects", "--quiet", sha],
    )
    .map(drop)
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

pub(crate) fn assert_checked_out(
    workspace: &Path,
    sha: &str,
    file: &str,
    expected: &[u8],
) -> Result<()> {
    assert_eq!(git(workspace, &["rev-parse", "HEAD"])?, sha);
    assert_eq!(std::fs::read(workspace.join(file))?, expected);
    Ok(())
}

pub(crate) fn repairs_with_loose_copies(
    rig: &Rig,
    live: &Scratch,
    sha: &str,
    specs: &[String],
    delta: u64,
    file: &str,
    expected: &[u8],
) -> Result<()> {
    let mirror = rig.mirror();
    let work = rig.root.join("work");
    let (first, rest) = specs.split_first().context("a spec to damage")?;
    let mut damaged = vec![corrupt_packed(&mirror, first, delta)?];
    for spec in rest {
        damaged.push(damage_packed(&mirror, spec, delta)?);
    }
    for (found, spec) in damaged.iter().zip(specs) {
        assert_eq!(found.id, git(&work, &["rev-parse", spec])?);
    }
    let before = pack_dir(&mirror)?;
    for name in damaged.iter().flat_map(|found| &found.packs) {
        assert!(before.contains_key(name), "{name} is not listed");
    }
    run_checked_out(rig, sha, file, expected)?;
    let refetched = rig.refetches();
    run_checked_out(rig, sha, file, expected)?;
    assert_eq!(
        rig.refetches(),
        refetched,
        "a repaired mirror was refetched"
    );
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
    assert_mirror_verifies(&mirror, sha)?;
    assert_workspace_intact(live)?;
    for found in &damaged {
        let loose = loose_of(&mirror, &found.id);
        assert!(loose.is_file(), "no loose copy at {}", loose.display());
        git(&live.workspace(), &["cat-file", "-p", &found.id])?;
    }
    assert_checked_out(&live.workspace(), sha, file, expected)
}

#[test]
fn a_corrupt_packed_blob_is_repaired_with_a_loose_copy() -> Result<()> {
    let rig = Rig::new()?;
    let live = warm(&rig, &rig.head)?;
    let spec = format!("{}:second", rig.head);
    repairs_with_loose_copies(&rig, &live, &rig.head, &[spec], 3, "second", b"second")
}

#[test]
fn a_corrupt_packed_tree_is_repaired_with_a_loose_copy() -> Result<()> {
    let rig = Rig::new()?;
    let live = warm(&rig, &rig.head)?;
    let spec = format!("{}^{{tree}}", rig.head);
    repairs_with_loose_copies(&rig, &live, &rig.head, &[spec], 3, "second", b"second")
}

#[test]
fn a_corrupt_packed_binary_blob_is_repaired_byte_for_byte() -> Result<()> {
    let rig = Rig::new()?;
    let (sha, bytes) = commit_binary(&rig)?;
    let live = warm(&rig, &sha)?;
    let spec = format!("{sha}:blob.bin");
    repairs_with_loose_copies(&rig, &live, &sha, &[spec], 3, "blob.bin", &bytes)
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
