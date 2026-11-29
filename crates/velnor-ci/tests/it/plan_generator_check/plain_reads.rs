// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use super::{FLAT, PINNED, merge, plan_with, world_over};
use crate::io::Repo;

const PLAIN: &str = "pub fn f() {}\n";
const EDITED: &str = "pub fn f() -> u32 { 1 }\n";
const INCLUDING: &str =
    "pub fn f() -> &'static str { include_str!(\"../../../../docs/goals.md\") }\n";

struct Calls {
    show: usize,
    cat_file: usize,
}

fn real_git() -> String {
    let found = Command::new("sh")
        .args(["-c", "command -v git"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    String::from_utf8_lossy(&found.stdout).trim().to_owned()
}

fn logging_git(folder: &Path, fault: &str) -> std::path::PathBuf {
    let bin = folder.join("bin");
    fs::create_dir_all(&bin).unwrap_or_else(|e| unreachable!("{e}"));
    let script = bin.join("git");
    let log = folder.join("calls.log");
    fs::write(
        &script,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$*\" >> '{}'\ncase \"$*\" in *' cat-file --batch') {fault} ;; esac\nexec '{}' \"$@\"\n",
            log.display(),
            real_git()
        ),
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    fs::set_permissions(&script, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| unreachable!("{e}"));
    bin
}

fn bulk(name: &str, count: usize, edit: impl Fn(usize) -> String) -> (String, Calls) {
    faulty(name, count, "", edit)
}

fn faulty(
    name: &str,
    count: usize,
    fault: &str,
    edit: impl Fn(usize) -> String,
) -> (String, Calls) {
    let repo = world_over(name, FLAT, PINNED, |repo| {
        for index in 0..count {
            repo.write_unstaged(&format!("crates/other/src/bulk/f{index}.rs"), PLAIN);
        }
    });
    merge(&repo, |repo| {
        for index in 0..count {
            repo.write_unstaged(&format!("crates/other/src/bulk/f{index}.rs"), &edit(index));
        }
    });
    let scratch = Repo::empty(&format!("{name}-git"));
    let bin = logging_git(scratch.root(), fault);
    let (_, values) = plan_with(&repo, |command| {
        let path = std::env::var("PATH").unwrap_or_default();
        command.env("PATH", format!("{}:{path}", bin.display()));
    });
    let log = fs::read_to_string(scratch.root().join("calls.log")).unwrap_or_default();
    let words = |word: &str| {
        log.lines()
            .filter(|line| line.split(' ').any(|part| part == word))
            .count()
    };
    let decision = values
        .get("lint_generated_check")
        .cloned()
        .unwrap_or_default();
    (
        decision,
        Calls {
            show: log
                .lines()
                .filter(|line| line.contains(" show ") && line.contains(".rs"))
                .count(),
            cat_file: words("cat-file"),
        },
    )
}

#[test]
fn plain_source_reads_use_a_constant_number_of_git_processes() {
    let (decision, calls) = bulk("gc-plain-reads", 256, |_| EDITED.to_owned());
    assert_eq!(decision, "skip");
    assert_eq!(calls.show, 0);
    assert!((1..=2).contains(&calls.cat_file), "{}", calls.cat_file);
}

#[test]
fn a_file_that_is_not_plain_is_still_reported_not_plain() {
    let (decision, _) = bulk("gc-not-plain", 3, |index| {
        if index == 1 { INCLUDING } else { EDITED }.to_owned()
    });
    assert_eq!(decision, "run");
    let (control, _) = bulk("gc-all-plain", 3, |_| EDITED.to_owned());
    assert_eq!(control, "skip");
}

#[test]
fn more_than_the_cap_of_edited_sources_are_all_unplain_without_reading_blobs() {
    let (decision, calls) = bulk("gc-over-cap", 257, |_| EDITED.to_owned());
    assert_eq!(decision, "run");
    assert_eq!(calls.cat_file, 0);
    assert_eq!(calls.show, 0);
}

const FAULTS: [(&str, &str); 4] = [
    ("truncated", "printf 'abc blob 100\\nshort'; exit 0"),
    ("garbled", "printf 'abc blob notanumber\\n'; exit 0"),
    ("killed", "kill -9 $$"),
    (
        "not-a-blob",
        "while read -r line; do printf '%s tree 5\\nabcde\\n' \"$line\"; done; exit 0",
    ),
];

#[test]
fn a_batch_read_that_fails_or_answers_with_a_non_blob_runs_the_generated_check() {
    for (name, fault) in FAULTS {
        let (decision, calls) =
            faulty(&format!("gc-fault-{name}"), 3, fault, |_| EDITED.to_owned());
        assert_eq!(decision, "run", "{name}");
        assert_eq!(calls.show, 0, "{name}");
    }
}
