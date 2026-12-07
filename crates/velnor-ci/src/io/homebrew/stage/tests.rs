// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use super::{FILE_MODE, open_directory, write_record_at};

static NEXT_TEMP_DIRECTORY: AtomicU64 = AtomicU64::new(0);

fn temporary_directory() -> std::io::Result<PathBuf> {
    let base = fs::canonicalize(std::env::temp_dir())?;
    loop {
        let candidate = base.join(format!(
            "velnor-stage-record-{}-{}",
            std::process::id(),
            NEXT_TEMP_DIRECTORY.fetch_add(1, Ordering::Relaxed)
        ));
        match fs::create_dir(&candidate) {
            Ok(()) => return fs::canonicalize(candidate),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
}

#[test]
fn writing_uses_the_open_parent_after_its_path_is_replaced_with_a_symlink()
-> Result<(), Box<dyn std::error::Error>> {
    let root = temporary_directory()?;
    let checked_directory = root.join("checked");
    let held_directory = root.join("held");
    let outside_directory = root.join("outside");
    fs::create_dir(&checked_directory)?;
    fs::create_dir(&outside_directory)?;
    let checked_directory = fs::canonicalize(checked_directory)?;
    let record_path = checked_directory.join("record.json");
    let parent_handle = open_directory(&checked_directory, &record_path)?;

    fs::rename(&checked_directory, &held_directory)?;
    symlink(&outside_directory, &checked_directory)?;
    write_record_at(
        &parent_handle,
        OsStr::new("record.json"),
        &record_path,
        "verified\n",
    )?;

    assert_eq!(
        fs::read_to_string(held_directory.join("record.json"))?,
        "verified\n"
    );
    assert_eq!(
        fs::metadata(held_directory.join("record.json"))?
            .permissions()
            .mode()
            & 0o777,
        FILE_MODE
    );
    assert!(!outside_directory.join("record.json").exists());
    fs::remove_dir_all(root)?;
    Ok(())
}
