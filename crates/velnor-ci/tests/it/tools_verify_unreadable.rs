// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;

use velnor_ci::tools_verify::{Verb, digest};
use velnor_ci::tools_verify_step::run;

use crate::tools_verify::{context, job, recorded};

fn failure(job: &crate::tools_verify::Job, anchor: &str) -> String {
    match run(Verb::Check, &context(job, anchor, "push")) {
        Err(error) => error.to_string(),
        Ok(notice) => unreachable!("the check went on: {notice}"),
    }
}

#[test]
fn a_parent_that_is_a_file_is_reported_as_not_a_directory() {
    let job = job("tools-verify-parent-file");
    let anchor = recorded(&job);
    fs::remove_dir_all(job.home.join(".local")).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(job.home.join(".local"), "not a directory").unwrap_or_else(|e| unreachable!("{e}"));
    let message = failure(&job, &anchor);
    assert!(message.contains("not a directory"), "{message}");
    assert!(message.contains(".local/share"), "{message}");
    assert!(!message.contains("symlinked"), "{message}");
    let digested = digest(&job.home).err().unwrap_or_default();
    assert!(digested.contains("not a directory"), "{digested}");
}

#[test]
fn an_unreadable_parent_is_reported_as_permission_denied() {
    let job = job("tools-verify-parent-denied");
    let anchor = recorded(&job);
    let parent = job.home.join(".cargo");
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o000))
        .unwrap_or_else(|e| unreachable!("{e}"));
    if fs::read_dir(&parent).is_ok() {
        fs::set_permissions(&parent, fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| unreachable!("{e}"));
        return;
    }
    let message = failure(&job, &anchor);
    let digested = digest(&job.home).err().unwrap_or_default();
    fs::set_permissions(&parent, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(message.contains("permission denied"), "{message}");
    assert!(message.contains(".cargo"), "{message}");
    assert!(!message.contains("symlinked"), "{message}");
    assert!(digested.contains("permission denied"), "{digested}");
}
