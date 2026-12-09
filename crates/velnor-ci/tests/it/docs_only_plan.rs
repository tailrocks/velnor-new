// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use velnor_model::{ChangeSet, InputKey, InputOwner, PackageName, RepoPath, RustSelection};
use velnor_rust::{LOCK_PATH, detect, select};

use crate::io::Repo;
use crate::io_plan::{plan_command, selected};

fn planned_at(pin: Option<&str>, file: &str) -> Vec<(String, String)> {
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
fn a_docs_only_change_plans_by_the_helper_the_pin_names() {
    let before = planned_at(Some("0.1.116"), "docs/goals.md");
    assert!(
        before
            .iter()
            .any(|(name, reason)| name == "velnor-runner-host" && reason == "unresolved-include"),
        "{before:?}"
    );
    assert!(
        before.iter().any(|(name, _)| name == "velnor-runner-cli"),
        "{before:?}"
    );
    assert_eq!(planned_at(Some("0.1.117"), "docs/goals.md"), []);
}

#[test]
fn a_docs_only_change_selects_nothing_at_the_pin_the_repository_ships() {
    assert_eq!(planned_at(None, "docs/goals.md"), []);
    let source = planned_at(None, "crates/velnor-runner-cli/src/main.rs");
    assert!(
        source.iter().any(|(name, _)| name == "velnor-runner-cli"),
        "{source:?}"
    );
    assert!(
        !source.iter().any(|(name, _)| name == "velnor-runner-host"),
        "{source:?}"
    );
}

#[test]
fn a_docs_change_selects_the_owner_of_an_excluded_symlink_module() {
    let repo = Repo::new("excluded-symlink-module");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.99.1\"\n"),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"app\", \"unrelated\"]\nexclude = [\"fixtures\"]\nresolver = \"3\"\n",
        ),
        ("Cargo.lock", "version = 4\n"),
        (".velnor/rust-ci.toml", "exclude = [\"fixtures/**\"]\n"),
        ("app/Cargo.toml", "[package]\nname = \"app\"\nedition = \"2024\"\n"),
        ("app/src/lib.rs", "#[path = \"../../fixtures/linked.rs\"]\nmod linked;\n"),
        ("unrelated/Cargo.toml", "[package]\nname = \"unrelated\"\nedition = \"2024\"\n"),
        ("unrelated/src/lib.rs", ""),
        ("fixtures/Cargo.toml", "[package]\nname = \"fixture\"\n"),
        ("fixtures/src/lib.rs", ""),
        ("docs/code.rs", "pub const DATA: &str = \"\";\n"),
        ("docs/embedded.txt", "only the symlink target reads this"),
    ]);
    std::os::unix::fs::symlink("../docs/code.rs", repo.root().join("fixtures/linked.rs"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    repo.git(&["add", "fixtures/linked.rs"]);
    repo.commit();
    repo.write_unstaged(
        "docs/code.rs",
        "pub const DATA: &str = include_str!(\"../docs/embedded.txt\");\n",
    );
    let output = plan_command(&repo)
        .args(["plan", "--explain", "--changed", "docs/code.rs"])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(output.status.success(), "{output:?}");
    let report = selected(&output);
    let selection: Vec<_> = report
        .lines()
        .take_while(|line| !line.starts_with("check does less: "))
        .collect();
    assert_eq!(selection, ["Cargo.toml: some", "  app unresolved-include"]);
    let checkout =
        velnor_gen::io::read_recorded_checkout(repo.root()).unwrap_or_else(|e| unreachable!("{e}"));
    let facts = detect(&checkout.view).unwrap_or_else(|e| unreachable!("{e}"));
    let app = InputOwner::at(
        PackageName::from_static("app"),
        RepoPath::from_static("app/Cargo.toml"),
    );
    assert_eq!(
        facts.compile_inputs.get(&InputKey::Unresolved),
        Some(&BTreeSet::from([app]))
    );
    assert!(
        !facts
            .compile_inputs
            .contains_key(&InputKey::Path(RepoPath::from_static("docs/embedded.txt")))
    );
}
