// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;

use anyhow::Result;

use crate::exec_support::Scratch;
use crate::native_cache_support::{Store, overwrite_entry, run, run_in, tar_member};

const NESTED: &str = "data\ndata/sub";

fn saved_with(store: &Store, paths: &str, script: &str) -> Result<()> {
    let saving = run(
        "cache-save",
        store,
        &[("key", "k-1"), ("path", paths), ("script", script)],
    )?;
    assert!(saving.succeeded(), "{}", saving.ran.stdout);
    assert!(
        saving.ran.has_line("Cache saved with key: k-1"),
        "{}",
        saving.ran.stdout
    );
    Ok(())
}

#[test]
fn a_nested_root_is_restored_below_its_outer_root_after_the_outer_replaced_a_link() -> Result<()> {
    let store = Store::new()?;
    let saving = run(
        "cache-save",
        &store,
        &[
            ("path", NESTED),
            (
                "script",
                "mkdir -p data/sub && printf outer > data/top && printf inner > data/sub/f",
            ),
        ],
    )?;
    assert!(saving.succeeded(), "{}", saving.ran.stdout);
    overwrite_entry(
        &store,
        &[
            tar_member(b"0/", b'5', b"", b""),
            tar_member(b"0/sub/", b'5', b"", b""),
            tar_member(b"0/top", b'0', b"", b"outer"),
            tar_member(b"1/", b'5', b"", b""),
            tar_member(b"1/f", b'0', b"", b"inner"),
        ],
    )?;
    let work = Scratch::new()?;
    let outside = work.workspace().with_file_name("outside");
    fs::create_dir_all(&outside)?;
    fs::create_dir_all(work.workspace())?;
    symlink(&outside, work.workspace().join("data"))?;
    let restored = run_in(work, "cache-restore-exact", &store, &[("path", NESTED)])?;
    assert!(restored.succeeded(), "{}", restored.ran.stdout);
    let data = restored.workspace_file("data");
    assert!(fs::symlink_metadata(&data)?.is_dir(), "{}", data.display());
    assert_eq!(fs::read_to_string(data.join("top"))?, "outer");
    assert_eq!(fs::read_to_string(data.join("sub/f"))?, "inner");
    assert!(fs::read_dir(&outside)?.next().is_none());
    Ok(())
}

#[test]
fn a_nested_root_under_an_outer_root_restored_as_a_file_is_refused() -> Result<()> {
    let store = Store::new()?;
    saved_with(
        &store,
        NESTED,
        "mkdir -p data/sub && printf hello > data/a.txt",
    )?;
    overwrite_entry(
        &store,
        &[
            tar_member(b"0", b'0', b"", b"file"),
            tar_member(b"1/", b'5', b"", b""),
        ],
    )?;
    let work = Scratch::new()?;
    let restored = run_in(work, "cache-restore-exact", &store, &[("path", NESTED)])?;
    assert_eq!(restored.ran.code, Some(1), "{}", restored.ran.stdout);
    assert!(
        restored
            .ran
            .stdout
            .contains("cache restore never writes through a link"),
        "{}",
        restored.ran.stdout
    );
    let data = restored.workspace_file("data");
    assert!(fs::symlink_metadata(&data)?.is_file(), "{}", data.display());
    Ok(())
}

#[test]
fn a_sibling_spelled_with_dotdot_does_not_nest_under_a_regular_root_or_descend_parent() -> Result<()>
{
    const PATHS: &str = "data\ndata/../other";
    let store = Store::new()?;
    saved_with(
        &store,
        PATHS,
        "mkdir -p data other && printf hello > data/a.txt",
    )?;
    overwrite_entry(
        &store,
        &[
            tar_member(b"0/", b'5', b"", b""),
            tar_member(b"1/", b'5', b"", b""),
            tar_member(b"1/f", b'0', b"", b"data"),
        ],
    )?;
    let work = Scratch::new()?;
    let restored = run_in(work, "cache-restore-exact", &store, &[("path", PATHS)])?;
    assert!(restored.succeeded(), "{}", restored.ran.stdout);
    assert_eq!(
        fs::read_to_string(restored.workspace_file("other/f"))?,
        "data"
    );

    let linked = Store::new()?;
    saved_with(
        &linked,
        PATHS,
        "mkdir -p data other && printf hello > data/a.txt",
    )?;
    overwrite_entry(
        &linked,
        &[
            tar_member(b"1/", b'5', b"", b""),
            tar_member(b"1/f", b'0', b"", b"data"),
            tar_member(b"0/", b'5', b"", b""),
        ],
    )?;
    let work = Scratch::new()?;
    fs::create_dir_all(work.workspace().join("sub/deep"))?;
    symlink("sub/deep", work.workspace().join("data"))?;
    let refused = run_in(work, "cache-restore-exact", &linked, &[("path", PATHS)])?;
    assert_eq!(refused.ran.code, Some(1), "{}", refused.ran.stdout);
    assert!(
        refused
            .ran
            .stdout
            .contains("leaves another declared path through a link"),
        "{}",
        refused.ran.stdout
    );
    assert!(!refused.workspace_file("sub/other").exists());
    Ok(())
}

#[test]
fn a_trailing_dotdot_path_does_not_follow_an_archive_link_into_another_root() -> Result<()> {
    let store = Store::new()?;
    saved_with(
        &store,
        ".\ndata/..",
        "mkdir -p data && printf hello > data/a.txt",
    )?;
    let work = Scratch::new()?;
    let temp = work.temp();
    fs::create_dir_all(temp.join("sub"))?;
    let target_text = "../temp/sub";
    overwrite_entry(
        &store,
        &[
            tar_member(b"0/data", b'2', target_text.as_bytes(), b""),
            tar_member(b"1/escaped", b'0', b"", b"escaped"),
        ],
    )?;
    let restored = run_in(
        work,
        "cache-restore-exact",
        &store,
        &[("path", ".\ndata/..")],
    )?;
    assert_eq!(restored.ran.code, Some(1), "{}", restored.ran.stdout);
    assert!(
        restored
            .ran
            .stdout
            .contains("leaves another declared path through a link"),
        "{}",
        restored.ran.stdout
    );
    assert!(fs::read_dir(temp.join("sub"))?.next().is_none());
    assert!(!temp.join("escaped").exists());
    Ok(())
}

#[test]
fn a_parent_component_nested_root_restores_after_the_outer_root_replaced_a_file() -> Result<()> {
    const PATHS: &str = "data\ndata/sub/../other";
    let store = Store::new()?;
    saved_with(
        &store,
        PATHS,
        "mkdir -p data/sub data/other && printf outer > data/top && printf inner > data/other/f",
    )?;
    overwrite_entry(
        &store,
        &[
            tar_member(b"0/", b'5', b"", b""),
            tar_member(b"0/sub/", b'5', b"", b""),
            tar_member(b"0/top", b'0', b"", b"outer"),
            tar_member(b"1/", b'5', b"", b""),
            tar_member(b"1/f", b'0', b"", b"inner"),
        ],
    )?;
    let work = Scratch::new()?;
    fs::create_dir_all(work.workspace())?;
    fs::write(work.workspace().join("data"), b"file")?;
    let restored = run_in(work, "cache-restore-exact", &store, &[("path", PATHS)])?;
    assert!(restored.succeeded(), "{}", restored.ran.stdout);
    let data = restored.workspace_file("data");
    assert!(fs::symlink_metadata(&data)?.is_dir(), "{}", data.display());
    assert_eq!(fs::read_to_string(data.join("top"))?, "outer");
    assert_eq!(fs::read_to_string(data.join("other/f"))?, "inner");
    Ok(())
}
