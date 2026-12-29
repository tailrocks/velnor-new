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

#[test]
fn walk_tree_reopens_an_evicted_frame_for_its_next_child() {
    let scratch = Scratch::new("escape-reopen");
    let root = scratch.0.join("store");
    let parent = root.join("a/b/c");
    let mut leaves = Vec::new();
    for branch in ["first", "second"] {
        let mut leaf = parent.join(branch);
        for level in 0..10 {
            leaf.push(format!("d{level}"));
        }
        std::fs::create_dir_all(&leaf).unwrap_or_else(|error| panic!("{error}"));
        leaves.push(leaf);
    }
    let (_roots, descriptors, _canonical) = open_root(&root);
    let cancelled = AtomicBool::new(false);
    let mut visited = Vec::new();

    walk_tree(&root, &descriptors[0], &cancelled, |parts, _, _| {
        visited.push(
            parts
                .iter()
                .map(|part| part.to_string_lossy().into_owned())
                .collect::<Vec<_>>()
                .join("/"),
        );
        Ok(())
    })
    .unwrap_or_else(|error| panic!("{error:?}"));

    assert_eq!(visited.len(), 26, "{visited:?}");
    for leaf in leaves {
        let relative = leaf
            .strip_prefix(&root)
            .unwrap_or_else(|error| panic!("{error}"));
        let relative = relative
            .components()
            .map(|part| part.as_os_str().to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("/");
        assert!(visited.iter().any(|path| path == &relative), "{relative}");
    }
}
