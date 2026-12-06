// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use velnor_ci::tools_verify::{Anchor, Discard, Verdict, check, digest, record};

use crate::tools_verify::{Job, checked, job, recorded, recording};

const PARENTS: [(&str, &str, &str); 2] = [
    ("cargo", ".cargo", "bin/cargo"),
    (
        "local",
        ".local",
        "share/mise/installs/cosign/3.0.0/bin/cosign",
    ),
];
const TOOL_ROOTS: [&str; 3] = [".local/share/mise", ".rustup", ".cargo/bin"];

fn linked_parent(job: &Job, parent: &str) -> PathBuf {
    let outside = job.root.join("outside").join(parent);
    fs::create_dir_all(outside.parent().unwrap_or(&job.root))
        .unwrap_or_else(|e| unreachable!("{e}"));
    fs::rename(job.home.join(parent), &outside).unwrap_or_else(|e| unreachable!("{e}"));
    symlink(&outside, job.home.join(parent)).unwrap_or_else(|e| unreachable!("{e}"));
    outside
}

#[test]
fn a_discard_never_deletes_through_a_symlinked_parent() {
    for (name, parent, probe) in PARENTS {
        let job = job(&format!("tools-verify-link-discard-{name}"));
        let outside = linked_parent(&job, parent);
        let verdict = checked(&job, "");
        assert!(
            matches!(verdict, Verdict::Discarded(_)),
            "{parent}: {verdict:?}"
        );
        assert!(
            outside.join(probe).is_file(),
            "{parent}: the outside tree lost {probe}"
        );
        for root in TOOL_ROOTS.iter().filter(|root| !root.starts_with(parent)) {
            assert!(
                fs::symlink_metadata(job.home.join(root)).is_err(),
                "{parent}: {root} was kept"
            );
        }
    }
}

#[test]
fn a_digest_never_verifies_through_a_symlinked_parent() {
    for (name, parent, probe) in PARENTS {
        let job = job(&format!("tools-verify-link-digest-{name}"));
        let anchor = recorded(&job);
        let outside = linked_parent(&job, parent);
        assert!(digest(&job.home).is_err(), "{parent}");
        assert!(
            matches!(
                checked(&job, &anchor),
                Verdict::Discarded(Discard::Unreadable(_))
            ),
            "{parent}"
        );
        assert!(outside.join(probe).is_file(), "{parent}");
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
fn a_symlinked_home_is_unverified_and_nothing_is_deleted() {
    let job = job("tools-verify-link-home");
    let anchor = recorded(&job);
    let linked = job.root.join("home-link");
    symlink(&job.home, &linked).unwrap_or_else(|e| unreachable!("{e}"));
    let verdict = check(&linked, &Anchor(&anchor), &job.anchor);
    assert!(
        matches!(verdict, Ok(Verdict::Discarded(Discard::Unreadable(_)))),
        "{verdict:?}"
    );
    for root in TOOL_ROOTS {
        assert!(job.home.join(root).exists(), "{root}");
    }
}
