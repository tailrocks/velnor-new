// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use uuid::Uuid;

use crate::exec_support::{Ran, Scratch};
use crate::native_cache_support::{Store, run, run_in};

const SENTINEL: &[u8] = b"velnor-confinement-sentinel";

fn refused(ran: &Ran) {
    assert!(
        ran.code.is_some_and(|code| code != 0),
        "exit {:?}\n{}\n{}",
        ran.code,
        ran.stdout,
        ran.stderr
    );
}

fn files(dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    let mut found = Vec::new();
    for item in fs::read_dir(dir).with_context(|| format!("read {}", dir.display()))? {
        let item = item?;
        let path = item.path();
        assert!(
            fs::symlink_metadata(&path)?.file_type().is_file(),
            "{}",
            path.display()
        );
        found.push((
            item.file_name().to_string_lossy().into_owned(),
            fs::read(&path)?,
        ));
    }
    found.sort();
    Ok(found)
}

fn plant(dir: &Path) -> Result<Vec<(String, Vec<u8>)>> {
    fs::create_dir_all(dir)?;
    fs::write(dir.join("marker.txt"), SENTINEL)?;
    files(dir)
}

struct Probe(PathBuf);

impl Probe {
    fn create() -> Result<Self> {
        let path = PathBuf::from(format!("/tmp/velnor-cache-probe-{}", Uuid::new_v4()));
        fs::create_dir_all(&path)?;
        fs::write(path.join("marker.txt"), SENTINEL)?;
        Ok(Self(path))
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn an_absolute_directory_outside_the_roots_is_not_saved_and_restore_does_not_recreate_it()
-> Result<()> {
    let probe = Probe::create()?;
    let path = probe.0.to_str().context("probe path is utf-8")?.to_owned();
    let store = Store::new()?;
    let saved = run(
        "cache-save",
        &store,
        &[("path", &path), ("key", "outside"), ("script", "true")],
    )?;
    refused(&saved.ran);
    let keys: Vec<_> = store
        .entries()?
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    assert!(keys.is_empty(), "{keys:?}");
    assert_eq!(fs::read(probe.0.join("marker.txt"))?, SENTINEL);
    fs::remove_dir_all(&probe.0)?;
    let restored = run(
        "cache-restore-exact",
        &store,
        &[("path", &path), ("key", "outside")],
    )?;
    refused(&restored.ran);
    assert!(fs::symlink_metadata(&probe.0).is_err());
    Ok(())
}

#[test]
fn saving_a_workspace_sibling_leaves_it_unchanged() -> Result<()> {
    let store = Store::new()?;
    let work = Scratch::new()?;
    let sibling = work.workspace().with_file_name("sibling");
    let before = plant(&sibling)?;
    let saved = run_in(
        work,
        "cache-save",
        &store,
        &[
            ("path", "../sibling"),
            ("key", "sibling"),
            ("script", "true"),
        ],
    )?;
    refused(&saved.ran);
    let keys: Vec<_> = store
        .entries()?
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    assert!(keys.is_empty(), "{keys:?}");
    assert_eq!(
        files(&saved.work.workspace().with_file_name("sibling"))?,
        before
    );
    Ok(())
}

#[test]
fn restoring_a_workspace_sibling_leaves_it_unchanged() -> Result<()> {
    let store = Store::new()?;
    let work = Scratch::new()?;
    let sibling = work.workspace().with_file_name("sibling");
    let before = plant(&sibling)?;
    let restored = run_in(
        work,
        "cache-restore-exact",
        &store,
        &[("path", "../sibling"), ("key", "sibling")],
    )?;
    refused(&restored.ran);
    assert_eq!(
        files(&restored.work.workspace().with_file_name("sibling"))?,
        before
    );
    Ok(())
}

#[test]
fn saving_and_restoring_through_a_symlinked_parent_leaves_the_outside_file() -> Result<()> {
    let store = Store::new()?;
    let work = Scratch::new()?;
    let outside = work.workspace().with_file_name("outside");
    let before = plant(&outside)?;
    fs::create_dir_all(work.workspace())?;
    symlink(&outside, work.workspace().join("a"))?;
    let saved = run_in(
        work,
        "cache-save",
        &store,
        &[
            ("path", "a/marker.txt"),
            ("key", "parent-link"),
            ("script", "true"),
        ],
    )?;
    refused(&saved.ran);
    let keys: Vec<_> = store
        .entries()?
        .into_iter()
        .map(|entry| entry.key)
        .collect();
    assert!(keys.is_empty(), "{keys:?}");
    assert_eq!(
        files(&saved.work.workspace().with_file_name("outside"))?,
        before
    );
    let restored = run_in(
        saved.work,
        "cache-restore-exact",
        &store,
        &[("path", "a/marker.txt"), ("key", "parent-link")],
    )?;
    refused(&restored.ran);
    assert_eq!(
        files(&restored.work.workspace().with_file_name("outside"))?,
        before
    );
    Ok(())
}

#[test]
fn saving_the_workspace_directory_itself_stores_the_cache() -> Result<()> {
    let store = Store::new()?;
    let script = "printf 'velnor-confinement-sentinel' > marker.txt";
    let saved = run(
        "cache-save",
        &store,
        &[("path", "."), ("key", "workspace-root"), ("script", script)],
    )?;
    assert!(saved.succeeded(), "{}", saved.ran.stdout);
    assert!(
        !saved
            .ran
            .stdout
            .contains("path resolves outside the job workspace:"),
        "{}",
        saved.ran.stdout
    );
    let restored = run(
        "cache-restore-exact",
        &store,
        &[("path", "."), ("key", "workspace-root")],
    )?;
    assert!(restored.succeeded(), "{}", restored.ran.stdout);
    assert_eq!(fs::read(restored.workspace_file("marker.txt"))?, SENTINEL);
    Ok(())
}
