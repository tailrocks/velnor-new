// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use super::super::cleanup::sweep;
use super::super::dirs;
use super::super::flatten::Wedged;
use super::super::mountinfo::Mounts;

fn escaped(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\134")
        .replace(' ', "\\040")
        .replace('\t', "\\011")
        .replace('\n', "\\012")
}

fn table(mounted: &[&Path]) -> Mounts {
    let mut lines = vec![
        "1 0 0:1 / / rw - ext4 /dev/vda rw".to_owned(),
        "2 1 0:2 / /proc rw - proc proc rw".to_owned(),
    ];
    for (index, path) in mounted.iter().enumerate() {
        lines.push(format!(
            "{} 1 0:{} / {} rw - tmpfs tmpfs rw",
            10 + index,
            10 + index,
            escaped(path)
        ));
    }
    Mounts::parse(lines.join("\n").as_bytes()).unwrap_or_default()
}

fn parent(name: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("velnor-sandbox-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&path);
    assert!(std::fs::create_dir_all(&path).is_ok());
    path
}

fn job(parent: &Path, name: &str) -> PathBuf {
    let directory = parent.join(name);
    assert!(std::fs::create_dir_all(directory.join("tools")).is_ok());
    assert!(std::fs::write(directory.join("tools/precious"), b"kept").is_ok());
    directory
}

#[test]
fn a_mount_table_without_a_single_mount_point_is_refused() {
    for blind in [&b""[..], b"\n\n", b"garbage", b"1 2 3 4"] {
        assert_eq!(Mounts::parse(blind), Err(Wedged::MountTable), "{blind:?}");
    }
}

#[test]
fn removal_refuses_a_directory_with_a_mount_at_or_below_it_and_removes_nothing() {
    let work = parent("mounted");
    for below in ["1/tools", "1"] {
        let directory = job(&work, "1");
        let mounts = table(&[&work.join(below)]);
        let error = dirs::remove(&directory, &mounts).err();
        assert!(
            error
                .as_ref()
                .and_then(|error| error.downcast_ref::<Wedged>())
                .is_some_and(|wedged| matches!(wedged, Wedged::Mounted(_))),
            "{below}: {error:?}"
        );
        assert!(directory.join("tools/precious").exists(), "{below}");
    }
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn removal_removes_the_directories_when_nothing_is_mounted_in_them() {
    let work = parent("unmounted");
    let (first, second) = (job(&work, "1"), job(&work, "2"));
    let mounts = table(&[&work.join("3")]);
    assert!(dirs::remove(&first, &mounts).is_ok());
    assert!(dirs::remove(&second, &mounts).is_ok());
    assert!(!first.exists() && !second.exists());
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn the_sweep_keeps_a_reservation_with_a_mount_names_it_and_removes_the_others() {
    let work = parent("sweep-mounted");
    let (mounted, plain) = (job(&work, "1"), job(&work, "2"));
    let mounts = table(&[&mounted.join("tools")]);
    let left = sweep(std::slice::from_ref(&work), &mounts);
    assert_eq!(left.ok(), Some(["1".to_owned()].into()));
    assert!(mounted.join("tools/precious").exists());
    assert!(!plain.exists());
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn the_sweep_removes_every_reservation_and_names_nothing_when_nothing_is_mounted() {
    let work = parent("sweep-plain");
    let (first, second) = (job(&work, "1"), job(&work, "2"));
    let left = sweep(std::slice::from_ref(&work), &table(&[]));
    assert_eq!(left.ok(), Some(std::collections::BTreeSet::new()));
    assert!(!first.exists() && !second.exists());
    let _ = std::fs::remove_dir_all(work);
}

#[test]
fn a_mount_at_a_directory_named_with_a_space_a_tab_a_newline_or_a_backslash_is_found() {
    let mut removed = Vec::new();
    for name in ["a b", "a\\b", "a\tb", "a\nb"] {
        let work = parent("escaped");
        let directory = job(&work, name);
        let plain = job(&work, "2");
        let left = sweep(std::slice::from_ref(&work), &table(&[&directory]));
        if !directory.join("tools/precious").exists()
            || plain.exists()
            || left.ok() != Some([name.to_owned()].into())
        {
            removed.push(name);
        }
        let _ = std::fs::remove_dir_all(work);
    }
    assert!(removed.is_empty(), "{removed:?}");
}

#[test]
fn a_mount_point_that_shares_only_a_prefix_with_a_directory_does_not_hold_it() {
    let work = parent("prefix");
    let directory = job(&work, "1");
    let sibling = job(&work, "10");
    let mounts = table(&[&sibling.join("tools")]);
    assert!(dirs::remove(&directory, &mounts).is_ok());
    assert!(!directory.exists());
    assert!(sibling.join("tools/precious").exists());
    let _ = std::fs::remove_dir_all(work);
}
