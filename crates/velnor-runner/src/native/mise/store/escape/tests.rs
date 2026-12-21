// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;
use std::sync::mpsc;
use std::time::Duration;

use rustix::fs::open;

use super::super::super::testing::Scratch;
use super::resolve::{HOPS, MAX_REOPENS};
use super::*;

fn open_root(path: &Path) -> (Vec<PathBuf>, Vec<OwnedFd>, Vec<PathBuf>) {
    let fd = open(path, dir_flags(), Mode::empty())
        .unwrap_or_else(|error| panic!("open {}: {error}", path.display()));
    let canonical = std::fs::canonicalize(path)
        .unwrap_or_else(|error| panic!("canonicalize {}: {error}", path.display()));
    (vec![path.to_path_buf()], vec![fd], vec![canonical])
}

fn nested(root: &Path, depth: usize) -> PathBuf {
    let mut current = root.to_path_buf();
    for _ in 0..depth {
        current.push("d");
    }
    std::fs::create_dir_all(&current)
        .unwrap_or_else(|error| panic!("create depth {depth}: {error}"));
    current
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
fn refuse_escapes_scans_at_max_depth_and_refuses_one_level_deeper() {
    let scratch = Scratch::new("escape-depth");
    let root = scratch.0.join("store");
    let leaf = nested(&root, MAX_DEPTH);
    std::fs::write(leaf.join("ok"), "").unwrap_or_else(|error| panic!("{error}"));
    symlink("ok", leaf.join("internal")).unwrap_or_else(|error| panic!("{error}"));
    let cancelled = AtomicBool::new(false);

    let (roots, descriptors, canonical) = open_root(&root);
    let at_limit = refuse_escapes(&roots, &descriptors, &canonical, &cancelled);
    assert!(at_limit.is_ok(), "{at_limit:?}");

    let outside = scratch.0.join("outside");
    std::fs::create_dir_all(&outside).unwrap_or_else(|error| panic!("{error}"));
    symlink(&outside, leaf.join("escape")).unwrap_or_else(|error| panic!("{error}"));
    let (roots, descriptors, canonical) = open_root(&root);
    let escaped = refuse_escapes(&roots, &descriptors, &canonical, &cancelled);
    assert!(
        matches!(&escaped, Err(ExecError::Invalid(message)) if message.contains("leads out")),
        "{escaped:?}"
    );
    std::fs::remove_file(leaf.join("escape")).unwrap_or_else(|error| panic!("{error}"));

    std::fs::create_dir(leaf.join("too-deep")).unwrap_or_else(|error| panic!("{error}"));
    let (roots, descriptors, canonical) = open_root(&root);
    let deeper = refuse_escapes(&roots, &descriptors, &canonical, &cancelled);
    assert!(
        matches!(&deeper, Err(ExecError::Invalid(message)) if message.contains("maximum directory depth")),
        "{deeper:?}"
    );
}

#[test]
fn refuse_escapes_handles_a_fifo_and_a_link_to_it_without_blocking() {
    let scratch = Scratch::new("escape-fifo");
    let root = scratch.0.join("store");
    std::fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
    let fifo = root.join("pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap_or_else(|error| panic!("run mkfifo: {error}"));
    assert!(made.success());
    symlink("pipe", root.join("to-pipe")).unwrap_or_else(|error| panic!("{error}"));
    let (roots, descriptors, canonical) = open_root(&root);
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let cancelled = AtomicBool::new(false);
        let _ = sender.send(refuse_escapes(&roots, &descriptors, &canonical, &cancelled));
    });

    let decided = receiver.recv_timeout(Duration::from_secs(5));

    if decided.is_err() {
        let _writer = std::fs::OpenOptions::new().write(true).open(&fifo);
        panic!("refuse_escapes blocked on a FIFO inside the store");
    }
    assert!(matches!(decided, Ok(Ok(()))), "{decided:?}");
}

#[test]
fn refuse_escapes_enforces_the_hop_limit_regardless_of_visit_order() {
    let scratch = Scratch::new("escape-hops");
    let root = scratch.0.join("store");
    let sub = root.join("sub");
    std::fs::create_dir_all(&sub).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join("ok"), "").unwrap_or_else(|error| panic!("{error}"));
    for index in 1..=HOPS {
        let target = if index == HOPS {
            "ok".to_owned()
        } else {
            format!("l{}", index + 1)
        };
        symlink(target, root.join(format!("l{index}")))
            .unwrap_or_else(|error| panic!("link l{index}: {error}"));
    }
    let cancelled = AtomicBool::new(false);

    symlink("../l2", sub.join("l0")).unwrap_or_else(|error| panic!("{error}"));
    let (roots, descriptors, canonical) = open_root(&root);
    let at_limit = refuse_escapes(&roots, &descriptors, &canonical, &cancelled);
    assert!(at_limit.is_ok(), "{at_limit:?}");

    std::fs::remove_file(sub.join("l0")).unwrap_or_else(|error| panic!("{error}"));
    symlink("../l1", sub.join("l0")).unwrap_or_else(|error| panic!("{error}"));
    let (roots, descriptors, canonical) = open_root(&root);
    let over_limit = refuse_escapes(&roots, &descriptors, &canonical, &cancelled);
    assert!(
        matches!(&over_limit, Err(ExecError::Invalid(message)) if message.contains("leads out")),
        "{over_limit:?}"
    );
}

#[test]
fn refuse_escapes_enforces_the_reopen_work_budget() {
    let scratch = Scratch::new("escape-budget");
    let root = scratch.0.join("store");
    let sub = root.join("sub");
    std::fs::create_dir_all(&sub).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join("ok"), "").unwrap_or_else(|error| panic!("{error}"));
    for index in 0..MAX_REOPENS {
        symlink("../ok", sub.join(format!("s{index}")))
            .unwrap_or_else(|error| panic!("link s{index}: {error}"));
    }
    let cancelled = AtomicBool::new(false);

    let (roots, descriptors, canonical) = open_root(&root);
    let at_budget = refuse_escapes(&roots, &descriptors, &canonical, &cancelled);
    assert!(at_budget.is_ok(), "{at_budget:?}");

    symlink("../ok", sub.join("extra")).unwrap_or_else(|error| panic!("{error}"));
    let (roots, descriptors, canonical) = open_root(&root);
    let over_budget = refuse_escapes(&roots, &descriptors, &canonical, &cancelled);
    assert!(
        matches!(&over_budget, Err(ExecError::Invalid(message)) if message.contains("work budget")),
        "{over_budget:?}"
    );
}
