// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

mod git_cases;
mod git_expansion_cases;
mod git_guard_cases;
mod git_names;
mod module_walk;

use git_cases::{CLEAN, FLAGGED};
use git_expansion_cases::{CLEAN as EXPANSION_CLEAN, FLAGGED as EXPANSION_FLAGGED};
use git_guard_cases::{CLEAN as GUARD_CLEAN, FLAGGED as GUARD_FLAGGED};
use git_names::{breaks_the_guard_rules, names_git};
use module_walk::{Walk, walk};

pub(super) const HIDDEN_BY_THE_WRAPPER: [&str; 3] = ["git", "cargo", "sh"];

const ROOT: &str = "it/main.rs";
const TREE: &str = "it";
const GUARD_MODULE: [&str; 2] = ["no_programs", "git_scan"];
const HELPER_FILE: &str = "io_git.rs";
const GUARD_FILE: &str = "guard/module_walk.rs";

fn is_io_module(path: &Path) -> bool {
    path.components().any(|part| {
        let name = part.as_os_str().to_string_lossy();
        let stem = name.strip_suffix(".rs").unwrap_or(&name);
        stem == "io" || stem.starts_with("io_")
    })
}

fn is_guard_module(module: &[String]) -> bool {
    module.len() >= GUARD_MODULE.len()
        && module
            .iter()
            .zip(GUARD_MODULE)
            .all(|(name, expected)| name == expected)
}

fn offenders(walked: &Walk) -> Vec<String> {
    let mut found = walked.problems.clone();
    for compiled in &walked.files {
        let verdict = match compiled.path.strip_prefix(TREE) {
            Ok(inside) if is_io_module(inside) => None,
            Ok(_) => names_git(&compiled.file).then_some("starts git outside an io module"),
            Err(_) if is_guard_module(&compiled.module) => {
                breaks_the_guard_rules(&compiled.file).then_some("breaks the guard rules")
            }
            Err(_) => Some("is compiled from outside tests/it"),
        };
        found.extend(verdict.map(|why| format!("{} {why}", compiled.path.display())));
    }
    found
}

fn scan_case(main: &str, others: &[(&str, &str)]) -> Vec<String> {
    let read = |path: &Path| {
        if path == Path::new(ROOT) {
            return Some(main.to_string());
        }
        others
            .iter()
            .find(|(name, _)| Path::new(name) == path)
            .map(|(_, source)| (*source).to_string())
    };
    offenders(&walk(Path::new(ROOT), &read))
}

fn sources(directory: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            sources(&path, found)?;
        } else if path.extension().is_some_and(|extension| extension == "rs") {
            found.push(path);
        }
    }
    Ok(())
}

#[test]
fn the_scan_flags_every_way_to_start_git_and_nothing_else() {
    let missed: Vec<&str> = FLAGGED
        .iter()
        .chain(GUARD_FLAGGED)
        .chain(EXPANSION_FLAGGED)
        .filter(|(_, main, others)| scan_case(main, others).is_empty())
        .map(|(case, _, _)| *case)
        .collect();
    let wrong: Vec<&str> = CLEAN
        .iter()
        .chain(GUARD_CLEAN)
        .chain(EXPANSION_CLEAN)
        .filter(|(_, main, others)| !scan_case(main, others).is_empty())
        .map(|(case, _, _)| *case)
        .collect();
    assert!(missed.is_empty(), "not flagged: {missed:?}");
    assert!(wrong.is_empty(), "flagged: {wrong:?}");
}

#[test]
fn only_io_test_modules_start_git() -> Result<(), Box<dyn std::error::Error>> {
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests");
    let walked = walk(Path::new(ROOT), &|path: &Path| {
        fs::read_to_string(tests.join(path)).ok()
    });
    let compiled: BTreeSet<&Path> = walked
        .files
        .iter()
        .map(|compiled| compiled.path.as_path())
        .collect();
    assert!(compiled.contains(Path::new(TREE).join(HELPER_FILE).as_path()));
    assert!(compiled.contains(Path::new(GUARD_FILE)));
    let mut files = Vec::new();
    sources(&tests.join(TREE), &mut files)?;
    let mut unreached = Vec::new();
    for file in &files {
        if !compiled.contains(file.strip_prefix(&tests)?) {
            unreached.push(file.strip_prefix(&tests)?.display().to_string());
        }
    }
    assert!(unreached.is_empty(), "never compiled: {unreached:?}");
    let found = offenders(&walked);
    assert!(
        found.is_empty(),
        "tests start git outside an io module: {found:?}"
    );
    Ok(())
}
