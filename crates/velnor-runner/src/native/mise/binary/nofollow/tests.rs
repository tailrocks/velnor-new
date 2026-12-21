// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Write;
use std::os::unix::fs::{MetadataExt, symlink};
use std::path::Path;

use super::super::super::testing::Scratch;
use super::*;

fn open_dir(path: &Path) -> OwnedFd {
    open(path, directory(), Mode::empty())
        .unwrap_or_else(|error| panic!("open {}: {error}", path.display()))
}

fn inode(path: &Path) -> (u64, u64) {
    let meta = std::fs::symlink_metadata(path)
        .unwrap_or_else(|error| panic!("stat {}: {error}", path.display()));
    (meta.dev(), meta.ino())
}

#[test]
fn replace_file_installs_the_verified_partial_and_preserves_its_inode() {
    let scratch = Scratch::new("replace-ok");
    let dir = open_dir(&scratch.0);
    let mut source = create_file(&dir, "partial").unwrap_or_else(|error| panic!("{error}"));
    source
        .write_all(b"verified")
        .unwrap_or_else(|error| panic!("{error}"));
    let expected = inode(&scratch.0.join("partial"));

    let result = replace_file(&dir, "partial", "mise", &source);

    assert!(result.is_ok(), "{result:?}");
    assert!(!scratch.0.join("partial").exists());
    assert_eq!(
        std::fs::read(scratch.0.join("mise")).ok(),
        Some(b"verified".to_vec())
    );
    assert_eq!(inode(&scratch.0.join("mise")), expected);
}

#[test]
fn replace_file_refuses_a_partial_swapped_for_another_file_and_keeps_destination() {
    let scratch = Scratch::new("replace-swapped-file");
    let dir = open_dir(&scratch.0);
    let to = scratch.0.join("mise");
    std::fs::write(&to, b"sentinel").unwrap_or_else(|error| panic!("{error}"));
    let sentinel = inode(&to);
    let mut source = create_file(&dir, "partial").unwrap_or_else(|error| panic!("{error}"));
    source
        .write_all(b"verified")
        .unwrap_or_else(|error| panic!("{error}"));
    std::fs::remove_file(scratch.0.join("partial")).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(scratch.0.join("partial"), b"attacker")
        .unwrap_or_else(|error| panic!("{error}"));

    let result = replace_file(&dir, "partial", "mise", &source);

    assert!(
        matches!(&result, Err(ExecError::Invalid(message)) if message.contains("mise")),
        "{result:?}"
    );
    assert!(scratch.0.join("partial").symlink_metadata().is_err());
    assert_eq!(std::fs::read(&to).ok(), Some(b"sentinel".to_vec()));
    assert_eq!(inode(&to), sentinel);
}

#[test]
fn replace_file_refuses_a_partial_swapped_for_a_link_to_the_same_file() {
    let scratch = Scratch::new("replace-swapped-link");
    let dir = open_dir(&scratch.0);
    let to = scratch.0.join("mise");
    std::fs::write(&to, b"sentinel").unwrap_or_else(|error| panic!("{error}"));
    let sentinel = inode(&to);
    let mut source = create_file(&dir, "partial").unwrap_or_else(|error| panic!("{error}"));
    source
        .write_all(b"verified")
        .unwrap_or_else(|error| panic!("{error}"));
    let kept = scratch.0.join("kept");
    std::fs::rename(scratch.0.join("partial"), &kept).unwrap_or_else(|error| panic!("{error}"));
    symlink(&kept, scratch.0.join("partial")).unwrap_or_else(|error| panic!("{error}"));

    let result = replace_file(&dir, "partial", "mise", &source);

    assert!(
        matches!(&result, Err(ExecError::Invalid(message)) if message.contains("mise")),
        "{result:?}"
    );
    assert!(scratch.0.join("partial").symlink_metadata().is_err());
    assert_eq!(std::fs::read(&kept).ok(), Some(b"verified".to_vec()));
    assert_eq!(std::fs::read(&to).ok(), Some(b"sentinel".to_vec()));
    assert_eq!(inode(&to), sentinel);
}
