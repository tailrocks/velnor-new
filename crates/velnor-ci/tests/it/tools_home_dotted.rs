// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use velnor_ci::tools_local::{Outcome, Verb};
use velnor_ci::tools_verify::{Anchor, Discard, Recording, Verdict, check, digest, record};

use crate::tools_home_clear::{Node, go, node, stored_tools};

const TOOL_ROOTS: [&str; 3] = [".local/share/mise", ".rustup", ".cargo/bin"];

fn layout(name: &str) -> (Node, PathBuf, PathBuf) {
    let node = node(name);
    let outside = node.root.join("outside");
    stored_tools(&outside);
    fs::create_dir_all(outside.join("inner")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::create_dir_all(node.root.join("lexical")).unwrap_or_else(|e| unreachable!("{e}"));
    symlink(outside.join("inner"), node.root.join("lexical/link"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let home = node.root.join("lexical/link/..");
    (node, home, outside)
}

fn intact(outside: &std::path::Path) {
    for root in TOOL_ROOTS {
        assert!(outside.join(root).exists(), "{root} was deleted");
    }
}

#[test]
fn a_digest_never_reads_a_home_that_climbs_through_a_symlink() {
    let (_node, home, outside) = layout("tools-home-dotted-digest");
    assert!(digest(&home).is_err());
    intact(&outside);
}

#[test]
fn a_record_never_anchors_a_home_that_climbs_through_a_symlink() {
    let (node, home, outside) = layout("tools-home-dotted-record");
    let file = node.root.join("anchor/digest");
    let verdict = record(
        &home,
        &Recording {
            anchor: Anchor(""),
            file: &file,
            runner_temp: None,
            trusted: true,
            verified: false,
        },
    );
    assert!(
        matches!(verdict, Ok(Verdict::Differs(Discard::Unreadable(_)))),
        "{verdict:?}"
    );
    assert!(!file.exists());
    intact(&outside);
}

#[test]
fn a_check_fails_on_a_home_that_climbs_through_a_symlink() {
    let (node, home, outside) = layout("tools-home-dotted-check");
    let anchor = "a".repeat(64);
    let temp = node.root.join("temp");
    let verdict = check(
        &home,
        &temp,
        &Anchor(&anchor),
        &node.root.join("anchor/digest"),
    );
    assert!(verdict.is_err(), "{verdict:?}");
    intact(&outside);
}

#[test]
fn a_clear_refuses_a_home_that_climbs_through_a_symlink() {
    let (node, home, outside) = layout("tools-home-dotted-clear");
    let outcome = go(&node, Verb::Clear, &home);
    assert!(matches!(outcome, Outcome::Rejected(_)), "{outcome:?}");
    intact(&outside);
}

#[test]
fn a_restore_refuses_a_home_that_climbs_through_a_symlink() {
    let (node, home, outside) = layout("tools-home-dotted-restore");
    let saved = go(&node, Verb::Save, &outside);
    assert!(matches!(saved, Outcome::Saved { .. }), "{saved:?}");
    let outcome = go(&node, Verb::Restore, &home);
    assert!(matches!(outcome, Outcome::Rejected(_)), "{outcome:?}");
    intact(&outside);
}

#[test]
fn a_save_refuses_a_home_that_climbs_through_a_symlink() {
    let (node, home, outside) = layout("tools-home-dotted-save");
    let outcome = go(&node, Verb::Save, &home);
    assert!(matches!(outcome, Outcome::Failed(_)), "{outcome:?}");
    intact(&outside);
}
