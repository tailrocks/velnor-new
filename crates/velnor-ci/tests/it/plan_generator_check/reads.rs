// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;

use super::{FLAT, PINNED, merge, plan_with, world_over};
use crate::io::Repo;

pub(super) struct Planned {
    pub(super) decision: String,
    pub(super) calls: Vec<String>,
}

impl Planned {
    pub(super) fn count(&self, subcommand: &str) -> usize {
        self.calls
            .iter()
            .filter(|call| call.split(' ').next() == Some(subcommand))
            .count()
    }

    pub(super) fn blob_reads(&self) -> usize {
        self.calls
            .iter()
            .filter(|call| call.starts_with("show ") && call.contains(".rs"))
            .count()
    }
}

pub(super) fn planned(repo: &Repo, failing: &str) -> Planned {
    let bin = repo.root().join("git-bin");
    let log = repo.root().join("git-calls");
    fs::create_dir_all(&bin).unwrap_or_else(|e| unreachable!("{e}"));
    let wrapper = bin.join("git");
    fs::write(
        &wrapper,
        format!(
            "#!/bin/sh\nlog={log:?}\nfailing={failing:?}\nsubcommand() {{\n  while [ $# -gt 0 ]; do\n    case \"$1\" in\n      -C|-c) shift 2 ;;\n      -*) shift ;;\n      *) printf '%s\\n' \"$*\" >> \"$log\"; sub=$1; return ;;\n    esac\n  done\n}}\nsubcommand \"$@\"\nif [ \"$sub\" = \"$failing\" ]; then exit 1; fi\nPATH=${{PATH#*:}}\nexec git \"$@\"\n",
            log = log.display().to_string(),
        ),
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755))
        .unwrap_or_else(|e| unreachable!("{e}"));
    let (_, values) = plan_with(repo, Some(&bin));
    let calls = fs::read_to_string(&log)
        .unwrap_or_default()
        .lines()
        .map(str::to_owned)
        .collect();
    Planned {
        decision: values
            .get("lint_generated_check")
            .cloned()
            .unwrap_or_else(|| "absent".to_owned()),
        calls,
    }
}

pub(super) fn many(name: &str, count: usize, pad: usize) -> Planned {
    let source = |value: u32| {
        format!(
            "pub const PAD: &str = \"{}\";\npub fn f() -> u32 {{ {value} }}\n",
            "x".repeat(pad)
        )
    };
    let repo = world_over(name, FLAT, PINNED, |repo| {
        for index in 0..count {
            repo.write_unstaged(&format!("crates/other/src/bulk/f{index}.rs"), &source(0));
        }
    });
    merge(&repo, |repo| {
        for index in 0..count {
            repo.write_unstaged(&format!("crates/other/src/bulk/f{index}.rs"), &source(1));
        }
    });
    planned(&repo, "none")
}

#[test]
fn plain_source_reads_use_a_constant_number_of_git_processes() {
    let run = many("gc-reads-constant", 256, 4096);
    assert_eq!(run.decision, "skip", "{:?}", run.calls);
    assert!(run.count("diff") > 0, "{:?}", run.calls.len());
    assert_eq!(run.blob_reads(), 0, "{:?}", run.calls);
    let batches = run.count("cat-file");
    assert!((1..=2).contains(&batches), "cat-file calls: {batches}");
}

#[test]
fn a_failed_batch_read_runs_the_generated_check_without_failing_the_plan() {
    let repo = world_over("gc-reads-failing", FLAT, PINNED, |repo| {
        repo.write_unstaged("crates/other/src/lib.rs", "pub fn o() -> u32 { 1 }\n");
    });
    merge(&repo, |repo| {
        repo.write("crates/other/src/lib.rs", "pub fn o() -> u32 { 2 }\n");
    });
    let run = planned(&repo, "cat-file");
    assert!(run.count("cat-file") > 0, "{:?}", run.calls);
    assert_eq!(run.decision, "run");
}

#[test]
fn a_file_name_holding_a_newline_is_read_as_one_path() {
    let name = "crates/other/src/we\nird.rs";
    let edit = |label: &str, after: &'static str| {
        let repo = world_over(&format!("gc-reads-newline-{label}"), FLAT, PINNED, |repo| {
            repo.write_unstaged(name, "pub fn w() -> u32 { 1 }\n");
        });
        merge(&repo, |repo| repo.write(name, after));
        planned(&repo, "none").decision
    };
    assert_eq!(edit("plain", "pub fn w() -> u32 { 2 }\n"), "skip");
    assert_eq!(
        edit(
            "include",
            "pub fn w() -> &'static str { include_str!(\"../../../docs/goals.md\") }\n"
        ),
        "run"
    );
}
