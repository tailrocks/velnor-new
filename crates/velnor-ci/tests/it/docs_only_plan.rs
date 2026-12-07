// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use velnor_model::{ChangeSet, RepoPath, RustSelection};
use velnor_rust::{LOCK_PATH, detect, select};

fn planned_at(pin: Option<&str>, file: &str, unresolved_include: bool) -> Vec<(String, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut view = velnor_gen::io::read_checkout(&root)
        .unwrap_or_else(|e| unreachable!("{e}"))
        .view;
    let lock = String::from_utf8_lossy(&view.files[&LOCK_PATH]).into_owned();
    let current = lock
        .lines()
        .find_map(|line| line.strip_prefix("version = \""))
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_else(|| unreachable!("{lock}"))
        .to_owned();
    if let Some(pin) = pin {
        view.files
            .insert(LOCK_PATH, lock.replacen(&current, pin, 1).into_bytes());
    }
    if unresolved_include {
        let source_path = concat!(
            "crates/velnor-runner-host/src/launch/jit_conflict/tests/",
            "inbox_fake.rs"
        );
        let source = RepoPath::new(source_path).unwrap_or_else(|e| unreachable!("{e}"));
        let mut text = String::from_utf8_lossy(&view.files[&source]).into_owned();
        text.push_str(
            "\nconst _: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), tail()));\n",
        );
        view.files.insert(source, text.into_bytes());
    }
    let facts = detect(&view).unwrap_or_else(|e| unreachable!("{e}"));
    let changes = ChangeSet {
        paths: BTreeSet::from([RepoPath::new(file).unwrap_or_else(|e| unreachable!("{e}"))]),
        base_files: BTreeMap::new(),
        head_files: BTreeMap::new(),
    };
    match select(&facts, &changes).into_values().next() {
        Some(RustSelection::Some(map)) => map
            .into_iter()
            .map(|(name, reason)| (name.to_string(), reason.to_string()))
            .collect(),
        Some(RustSelection::All(_)) => vec![("*".to_owned(), String::new())],
        _ => Vec::new(),
    }
}

#[test]
fn unresolved_include_reason_names_its_source_file() {
    let before = planned_at(Some("0.1.116"), "docs/goals.md", false);
    assert!(
        before
            .iter()
            .any(|(name, reason)| {
                name == "velnor-runner-host"
                    && reason
                        == "unresolved-include crates/velnor-runner-host/src/compile_identity.rs"
            }),
        "{before:?}"
    );
    assert!(
        before.iter().any(|(name, _)| name == "velnor-runner-cli"),
        "{before:?}"
    );
    assert_eq!(planned_at(Some("0.1.117"), "docs/goals.md", false), []);
}

#[test]
fn unresolved_include_tail_selects_its_package_and_names_its_source_file() {
    let selected = planned_at(None, "docs/goals.md", true);
    let expected_reason = format!(
        "unresolved-include {}",
        concat!(
            "crates/velnor-runner-host/src/launch/jit_conflict/tests/",
            "inbox_fake.rs"
        )
    );
    assert!(
        selected.iter().any(|(name, found_reason)| {
            name == "velnor-runner-host" && found_reason == &expected_reason
        }),
        "{selected:?}"
    );
    assert!(
        !selected.iter().any(|(name, _)| name == "velnor-gen"),
        "{selected:?}"
    );
}

#[test]
fn a_docs_only_change_selects_nothing_at_the_pin_the_repository_ships() {
    assert_eq!(planned_at(None, "docs/goals.md", false), []);
    let source = planned_at(None, "crates/velnor-runner-cli/src/main.rs", false);
    assert!(
        source.iter().any(|(name, _)| name == "velnor-runner-cli"),
        "{source:?}"
    );
    assert!(
        !source.iter().any(|(name, _)| name == "velnor-runner-host"),
        "{source:?}"
    );
}
