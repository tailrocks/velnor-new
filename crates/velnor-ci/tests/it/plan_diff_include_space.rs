// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;

use crate::io::Repo;
use crate::io_plan::{plan_command, selected};
use crate::plan_diff_forced_repo::{Package, commit, planned, request};
use crate::plan_diff_repo::git;

const CONFIG: &str = "[stacks]\nignore = []\n\n[stacks.rust]\nnon_inputs = [\"docs/**\"]\n";
const PATH: &str = "b/data.txt";

#[test]
fn next_line_before_include_str_records_the_same_read() {
    let space = recorded("const DATA: &str = include_str!(\"../../b/data.txt\");\n");
    let next_line = recorded("const DATA: &str = \u{0085}include_str!(\"../../b/data.txt\");\n");
    let continued = recorded("const DATA: &str = include_str\u{00e9}!(\"../../b/data.txt\");\n");
    assert_eq!(space, read_of(PATH));
    assert_eq!(next_line, read_of(PATH));
    assert_eq!(continued, Recorded::missing());
}

#[derive(Debug, PartialEq, Eq)]
struct Recorded {
    selection: Option<String>,
    plan: Option<String>,
}

impl Recorded {
    fn missing() -> Self {
        Self {
            selection: None,
            plan: None,
        }
    }
}

#[test]
fn a_trailing_comma_records_the_included_file_and_a_later_argument_stays_unresolved() {
    let comma = explain(
        "const DATA: &str = include_str!(\"b/data.txt\",);\n",
        "a/src/b/data.txt",
    );
    let extra = explain(
        "const DATA: &str = include_str!(\"b/data.txt\", other);\n",
        "b/src/lib.rs",
    );
    assert_eq!(line_after(&comma, "a input:"), Some("a/src/b/data.txt"));
    assert_eq!(
        line_after(&extra, "a "),
        Some("unresolved-include a/src/lib.rs")
    );
}

#[test]
fn a_concat_trailing_comma_records_the_included_file_and_a_later_argument_stays_unresolved() {
    let lock = super::plan_generator_check::helper_lock("0.1.117");
    let comma = explain_locked(
        "const DATA: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/src/b/data.txt\"),);\n",
        "a/src/b/data.txt",
        Some(&lock),
    );
    let extra = explain_locked(
        "const DATA: &str = include_str!(concat!(env!(\"CARGO_MANIFEST_DIR\"), \"/src/b/data.txt\"), \"../../b/data.txt\");\n",
        "b/src/lib.rs",
        Some(&lock),
    );
    assert_eq!(line_after(&comma, "a input:"), Some("a/src/b/data.txt"));
    assert_eq!(
        line_after(&extra, "a "),
        Some("unresolved-include a/src/lib.rs")
    );
}

fn explain(source: &str, changed: &str) -> String {
    explain_locked(source, changed, None)
}

fn explain_locked(source: &str, changed: &str, lock: Option<&str>) -> String {
    let repo = Repo::new("include-tail");
    let mut files = vec![
        ("mise.toml", "[tools]\nrust = \"1.99.1\"\n"),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"a\", \"b\", \"leaf\"]\nresolver = \"3\"\n",
        ),
        ("Cargo.lock", "version = 4\n"),
        (".velnor/config.toml", CONFIG),
        ("a/Cargo.toml", package("a")),
        ("a/src/lib.rs", source),
        ("a/src/b/data.txt", "data\n"),
        ("b/Cargo.toml", package("b")),
        ("b/src/lib.rs", "pub fn f() {}\n"),
        ("leaf/Cargo.toml", package("leaf")),
        ("leaf/src/lib.rs", "pub fn f() {}\n"),
    ];
    if let Some(lock) = lock {
        files.push((".velnor/rust-ci.lock", lock));
    }
    repo.write_all(&files);
    repo.commit();
    let output = plan_command(&repo)
        .args(["plan", "--explain", "--changed", changed])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let report = selected(&output);
    assert!(output.status.success(), "{report} {output:?}");
    report
}

fn line_after<'a>(report: &'a str, prefix: &str) -> Option<&'a str> {
    report
        .lines()
        .find_map(|line| line.trim().strip_prefix(prefix))
}

fn read_of(path: &str) -> Recorded {
    Recorded {
        selection: Some(path.to_owned()),
        plan: Some(path.to_owned()),
    }
}

fn recorded(source: &str) -> Recorded {
    let repo = Repo::new("include-space");
    repo.write_all(&[
        ("mise.toml", "[tools]\nrust = \"1.99.1\"\n"),
        (
            "Cargo.toml",
            "[workspace]\nmembers = [\"a\", \"b\", \"leaf\"]\nresolver = \"3\"\n",
        ),
        ("Cargo.lock", "version = 4\n"),
        (".velnor/config.toml", CONFIG),
        ("a/Cargo.toml", package("a")),
        ("a/src/lib.rs", source),
        ("b/Cargo.toml", package("b")),
        ("b/src/lib.rs", "pub fn f() {}\n"),
        ("leaf/Cargo.toml", package("leaf")),
        ("leaf/src/lib.rs", "pub fn f() {}\n"),
        (PATH, "data\n"),
    ]);
    let base = commit(repo.root(), "base");
    fs::write(repo.root().join(PATH), "changed\n").unwrap_or_else(|e| unreachable!("{e}"));
    git(repo.root(), &["add", "--", PATH]);
    let head = commit(repo.root(), "change");
    let packages = ["a", "b", "leaf"].map(|name| Package {
        name: name.to_owned(),
        dir: name.to_owned(),
    });
    let plan = planned(repo.root(), &request(&packages, &base, &head));
    assert!(plan.skips("leaf"), "{}", plan.stderr);
    assert!(!plan.skips("b"), "{}", plan.stderr);
    let plan = (!plan.skips("a")).then(|| PATH.to_owned());
    let output = plan_command(&repo)
        .args(["plan", "--explain", "--changed", PATH])
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let report = selected(&output);
    assert!(output.status.success(), "{report} {output:?}");
    let selection = report
        .lines()
        .find_map(|line| line.trim().strip_prefix("a input:"))
        .map(str::to_owned);
    Recorded { selection, plan }
}

fn package(name: &str) -> &'static str {
    match name {
        "a" => "[package]\nname = \"a\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
        "b" => "[package]\nname = \"b\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
        _ => "[package]\nname = \"leaf\"\nversion = \"0.0.0\"\nedition = \"2024\"\n",
    }
}
