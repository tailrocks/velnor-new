// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;

use rustix::fs::open;

use super::super::super::testing::Scratch;
use super::*;

fn open_root(path: &Path) -> (Vec<PathBuf>, Vec<OwnedFd>, Vec<PathBuf>) {
    let fd = open(path, dir_flags(), Mode::empty())
        .unwrap_or_else(|error| panic!("open {}: {error}", path.display()));
    let canonical = std::fs::canonicalize(path)
        .unwrap_or_else(|error| panic!("canonicalize {}: {error}", path.display()));
    (vec![path.to_path_buf()], vec![fd], vec![canonical])
}

#[test]
fn refuse_escapes_stops_when_cancelled_flag_is_already_set() {
    let scratch = Scratch::new("escape-cancel");
    let root = scratch.0.join("store");
    std::fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join("file"), "").unwrap_or_else(|error| panic!("{error}"));
    symlink("file", root.join("link")).unwrap_or_else(|error| panic!("{error}"));
    let (roots, descriptors, canonical) = open_root(&root);
    let cancelled = AtomicBool::new(true);

    let result = refuse_escapes(&roots, &descriptors, &canonical, &cancelled);

    assert!(matches!(result, Err(ExecError::Cancelled)), "{result:?}");
}
