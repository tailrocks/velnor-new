// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use velnor_ci::tools_verify::{Discard, Verb, Verdict, digest, record};
use velnor_ci::tools_verify_step::run;

use crate::tools_verify::{Job, context, job, recorded, recording};

const PARENTS: [(&str, &str, &str); 3] = [
    ("cargo", ".cargo", ".cargo/bin/cargo"),
    (
        "local",
        ".local",
        ".local/share/mise/installs/cosign/3.0.0/bin/cosign",
    ),
    (
        "share",
        ".local/share",
        ".local/share/mise/installs/cosign/3.0.0/bin/cosign",
    ),
];
const LEAVES: [(&str, &str); 2] = [("rustup", ".rustup"), ("mise", ".local/share/mise")];
const TOOL_ROOTS: [&str; 3] = [".local/share/mise", ".rustup", ".cargo/bin"];

fn linked_parent(job: &Job, parent: &str) -> PathBuf {
    let outside = job.root.join("outside").join(parent);
    fs::create_dir_all(outside.parent().unwrap_or(&job.root))
        .unwrap_or_else(|e| unreachable!("{e}"));
    fs::rename(job.home.join(parent), &outside).unwrap_or_else(|e| unreachable!("{e}"));
    symlink(&outside, job.home.join(parent)).unwrap_or_else(|e| unreachable!("{e}"));
    outside
}

fn linked_leaf(job: &Job, leaf: &str) -> PathBuf {
    let outside = job.root.join("attacker");
    fs::create_dir_all(&outside).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(outside.join("git"), "EVIL").unwrap_or_else(|e| unreachable!("{e}"));
    fs::remove_dir_all(job.home.join(leaf)).unwrap_or_else(|e| unreachable!("{e}"));
    symlink(&outside, job.home.join(leaf)).unwrap_or_else(|e| unreachable!("{e}"));
    outside
}

fn error_of(job: &Job, anchor: &str, home: Option<PathBuf>) -> String {
    let mut ctx = context(job, anchor, "push");
    if let Some(home) = home {
        ctx.home = home;
    }
    match run(Verb::Check, &ctx) {
        Err(error) => error.to_string(),
        Ok(notice) => unreachable!("the check went on: {notice}"),
    }
}

#[test]
fn a_symlinked_leaf_is_unlinked_not_followed_and_the_notice_says_so() {
    for (name, leaf) in LEAVES {
        let job = job(&format!("tools-verify-leaf-{name}"));
        let anchor = recorded(&job);
        let outside = linked_leaf(&job, leaf);
        let notice = run(Verb::Check, &context(&job, &anchor, "push"))
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(
            notice.starts_with("::notice::the restored tools were discarded"),
            "{leaf}: {notice}"
        );
        assert!(
            notice.contains("unlinked") && notice.contains(leaf),
            "{leaf}: {notice}"
        );
        assert!(
            fs::symlink_metadata(job.home.join(leaf)).is_err(),
            "{leaf}: the link stays"
        );
        assert_eq!(
            fs::read_to_string(outside.join("git")).unwrap_or_default(),
            "EVIL",
            "{leaf}"
        );
        for root in [".local/share/mise", ".rustup"] {
            assert!(
                fs::symlink_metadata(job.home.join(root)).is_err(),
                "{leaf}: {root} stays"
            );
        }
        assert!(
            !job.root.join(velnor_model::TOOLS_STAGE_DIR).exists(),
            "{leaf}: the stage stays"
        );
        let written = fs::read_to_string(job.root.join("github_output")).unwrap_or_default();
        assert!(written.contains("verified=false"), "{leaf}: {written}");
    }
}

#[test]
fn a_symlinked_parent_fails_the_check_and_deletes_nothing() {
    for (name, parent, probe) in PARENTS {
        for anchor_kind in ["", "anchored"] {
            let job = job(&format!("tools-verify-parent-{name}-{anchor_kind}"));
            let anchor = if anchor_kind.is_empty() {
                String::new()
            } else {
                recorded(&job)
            };
            let outside = linked_parent(&job, parent);
            let message = error_of(&job, &anchor, None);
            assert!(
                message.contains("does not support a symlinked"),
                "{parent}: {message}"
            );
            assert!(message.contains(parent), "{parent}: {message}");
            assert!(
                job.home.join(probe).is_file(),
                "{parent}: {probe} was touched"
            );
            assert!(outside.exists(), "{parent}");
            assert!(
                fs::symlink_metadata(job.home.join(parent))
                    .is_ok_and(|metadata| metadata.file_type().is_symlink()),
                "{parent}: the link was removed"
            );
        }
    }
}

#[test]
fn a_symlinked_home_fails_the_check_and_deletes_nothing() {
    let job = job("tools-verify-home-link");
    let anchor = recorded(&job);
    let linked = job.root.join("home-link");
    symlink(&job.home, &linked).unwrap_or_else(|e| unreachable!("{e}"));
    let message = error_of(&job, &anchor, Some(linked.clone()));
    assert!(
        message.contains("does not support a symlinked") && message.contains("HOME"),
        "{message}"
    );
    for root in TOOL_ROOTS {
        assert!(job.home.join(root).exists(), "{root}");
    }
}

#[test]
fn a_digest_never_verifies_through_a_symlinked_parent() {
    for (name, parent, probe) in PARENTS {
        let job = job(&format!("tools-verify-link-digest-{name}"));
        linked_parent(&job, parent);
        assert!(digest(&job.home).is_err(), "{parent}");
        assert!(job.home.join(probe).is_file(), "{parent}");
    }
}

#[test]
fn a_record_never_blesses_tools_behind_a_symlinked_parent() {
    for (name, parent, _) in PARENTS {
        let job = job(&format!("tools-verify-link-record-{name}"));
        let anchor = recorded(&job);
        linked_parent(&job, parent);
        let verdict = record(&job.home, &recording(&job, &anchor, true));
        assert!(
            matches!(verdict, Ok(Verdict::Differs(Discard::Unreadable(_)))),
            "{parent}: {verdict:?}"
        );
    }
}

#[test]
fn a_symlinked_stage_is_unlinked_not_followed_and_the_notice_says_so() {
    let job = job("tools-verify-leaf-stage");
    let anchor = recorded(&job);
    let stage = job.root.join(velnor_model::TOOLS_STAGE_DIR);
    let outside = job.root.join("attacker");
    fs::create_dir_all(&outside).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(outside.join("git"), "EVIL").unwrap_or_else(|e| unreachable!("{e}"));
    fs::remove_dir_all(&stage).unwrap_or_else(|e| unreachable!("{e}"));
    symlink(&outside, &stage).unwrap_or_else(|e| unreachable!("{e}"));
    let notice =
        run(Verb::Check, &context(&job, &anchor, "push")).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(notice.contains("unlinked"), "{notice}");
    assert!(fs::symlink_metadata(&stage).is_err(), "the link stays");
    assert_eq!(
        fs::read_to_string(outside.join("git")).unwrap_or_default(),
        "EVIL"
    );
    assert!(!job.home.join(".cargo/bin/git").exists());
}
