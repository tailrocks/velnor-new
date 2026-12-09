// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::Value;

use crate::plan_diff::read;
use crate::plan_diff_forced_repo::{RealTree, plan_change, real_tree, repository_root, worktrees};

const ARCHIVE_GUARD: &str = "velnor-archive-guard";
const WORKERS: usize = 4;
const GLOBAL: [&str; 4] = [".velnor/", ".github/", "Cargo.toml", "Cargo.lock"];

fn rows() -> Value {
    serde_json::from_str(include_str!("data/plan_forced/rows.json"))
        .unwrap_or_else(|e| unreachable!("{e}"))
}

fn names(value: &Value) -> BTreeSet<String> {
    value
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn text<'a>(row: &'a Value, key: &str) -> &'a str {
    row[key].as_str().unwrap_or_else(|| unreachable!("{key}"))
}

fn manifest_files(tree: &RealTree) -> BTreeSet<String> {
    let manifest = read(&repository_root().join("scripts/archive-guard-inputs.txt"));
    let mut found = BTreeSet::new();
    for line in manifest.lines().filter(|line| !line.trim().is_empty()) {
        let Some(path) = line.split_whitespace().last() else {
            continue;
        };
        let under = format!("{path}/");
        found.extend(
            tree.tracked
                .iter()
                .filter(|file| *file == path || file.starts_with(&under))
                .cloned(),
        );
    }
    found
        .into_iter()
        .filter(|file| !GLOBAL.iter().any(|global| file.starts_with(global)))
        .collect()
}

#[test]
fn a_change_skips_every_package_it_does_not_reach_except_the_declared_repository_walkers() {
    let tree = real_tree("forced-skip");
    let mut failures = Vec::new();
    let rows = rows();
    for scenario in rows["scenarios"].as_array().into_iter().flatten() {
        let changed = text(scenario, "changed");
        let mut selected = names(&scenario["selected"]);
        selected.extend(names(&rows["forced"]));
        let planned = plan_change(&tree.repo, &tree.packages, &tree.base, changed);
        for package in &tree.packages {
            if planned.skips(&package.name) == selected.contains(&package.name) {
                failures.push(format!(
                    "{changed}: {} should be {}",
                    package.name,
                    if selected.contains(&package.name) {
                        "selected"
                    } else {
                        "skipped"
                    }
                ));
            }
        }
        if !failures.is_empty() {
            failures.push(planned.stderr);
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

#[test]
fn a_change_to_a_file_a_package_reads_never_skips_that_package_in_the_real_tree() {
    let tree = real_tree("forced-reads");
    let mut pairs: Vec<(String, String)> = rows()["reads"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|row| {
            (
                text(row, "package").to_owned(),
                text(row, "changed").to_owned(),
            )
        })
        .collect();
    pairs.extend(
        manifest_files(&tree)
            .into_iter()
            .map(|file| (ARCHIVE_GUARD.to_owned(), file)),
    );
    for (_, changed) in &pairs {
        assert!(tree.tracked.contains(changed), "{changed} is not tracked");
    }
    let workers = worktrees(&tree, WORKERS);
    let failures: Vec<String> = std::thread::scope(|scope| {
        let handles: Vec<_> = workers
            .iter()
            .enumerate()
            .map(|(index, worker)| {
                let mine: Vec<&(String, String)> =
                    pairs.iter().skip(index).step_by(WORKERS).collect();
                let tree = &tree;
                scope.spawn(move || {
                    mine.into_iter()
                        .filter(|(package, changed)| {
                            plan_change(worker, &tree.packages, &tree.base, changed).skips(package)
                        })
                        .map(|(package, changed)| {
                            format!("{package} is skipped by a change to {changed}")
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles
            .into_iter()
            .flat_map(|handle| {
                handle
                    .join()
                    .unwrap_or_else(|_| unreachable!("worker panicked"))
            })
            .collect()
    });
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
