// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::Path;

use velnor_gen::helper_gates_tsv;
use velnor_test_support::ScratchDir;

use crate::helper_gate_census::{census, tree_census};

type TestResult = Result<(), Box<dyn Error>>;

const ROWS: usize = 317;
const REGENERATE: &str = "velnor-gen helper-gates > crates/velnor-gen/helper-gates.tsv";

fn root() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn id_is_well_formed(id: &str) -> bool {
    let name = id.split_once(':').is_none()
        && id.chars().next().is_some_and(|c| c.is_ascii_uppercase())
        && id.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
    let config = id
        .strip_prefix("rust-ci:")
        .or_else(|| id.strip_prefix("release:"))
        .is_some_and(|rest| {
            !rest.is_empty()
                && rest.chars().all(|c| {
                    c.is_ascii_lowercase()
                        || c.is_ascii_digit()
                        || matches!(c, '.' | '_' | '-' | '=' | '+' | '@' | '/')
                })
        });
    name || config
}

fn dump_problems(dump: &str) -> Vec<String> {
    let mut seen = BTreeSet::new();
    let mut problems = Vec::new();
    for (number, line) in dump.lines().enumerate() {
        let columns: Vec<&str> = line.split('\t').collect();
        let [id, patch, via] = columns.as_slice() else {
            problems.push(format!("line {}: expected 3 columns", number + 1));
            continue;
        };
        if !id_is_well_formed(id) {
            problems.push(format!("line {}: bad id {id}", number + 1));
        }
        if !seen.insert((*id).to_owned()) {
            problems.push(format!("line {}: duplicate id {id}", number + 1));
        }
        if patch.parse::<u64>().is_err() {
            problems.push(format!("line {}: bad patch {patch}", number + 1));
        }
        let hex = *via == "-"
            || ((7..=40).contains(&via.len())
                && via.chars().all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
        if !hex {
            problems.push(format!("line {}: bad via {via}", number + 1));
        }
    }
    problems
}

#[test]
fn tsv_is_the_registry() -> TestResult {
    let committed = fs::read_to_string(root().join("crates/velnor-gen/helper-gates.tsv"))?;
    assert!(
        committed == helper_gates_tsv(),
        "crates/velnor-gen/helper-gates.tsv does not match the registry; regenerate it with: {REGENERATE}"
    );
    Ok(())
}

#[test]
fn dump_rejects_a_duplicate_and_a_malformed_row() {
    let problems = dump_problems("A_HELPER\t1\t-\nA_HELPER\t2\t-\nlower\t3\t-\nB_HELPER\t4\tABCDEF1\nC_HELPER\t5\n");
    assert_eq!(
        problems,
        [
            "line 2: duplicate id A_HELPER",
            "line 3: bad id lower",
            "line 4: bad via ABCDEF1",
            "line 5: expected 3 columns",
        ]
    );
}

#[test]
fn real_dump_is_unique_well_formed_and_complete() {
    let dump = helper_gates_tsv();
    assert_eq!(dump_problems(&dump), Vec::<String>::new());
    assert_eq!(dump.lines().count(), ROWS);
    let mut sorted: Vec<&str> = dump.lines().collect();
    sorted.sort_unstable();
    assert_eq!(sorted, dump.lines().collect::<Vec<_>>());
}

#[test]
fn both_lint_tools_rows_have_distinct_ids() {
    let dump = helper_gates_tsv();
    let rows: Vec<&str> = dump.lines().filter(|line| line.contains("lint.tools")).collect();
    assert_eq!(rows, ["rust-ci:lint.tools\t89\t-", "rust-ci:lint.tools@alint\t126\tf45d50ee6c"]);
}

#[test]
fn census_finds_hidden_version_tuples() -> TestResult {
    for hidden in [
        "const A: (u64, u64, u64) = (0,1,5);",
        "const A: (u64, u64, u64) = (0,\n 1,\n 5);",
        "const A: (u64, u64, u64) = (0u8, 0x1, 1_0);",
        "const A: (u64, u64, u64) = (0, /*c*/ 1, 5);",
        "fn f() { assert!(x >= (0, 1, 5)); }",
        "fn f() { gate(\n File,\n \"key\",\n (0, 1, 5)); }",
        "const A: (u64, u64, u64) = (0, 1, 5,);",
    ] {
        assert_eq!(census(hidden)?.len(), 1, "{hidden}");
    }
    Ok(())
}

#[test]
fn census_ignores_what_is_not_a_gate() -> TestResult {
    for clean in [
        "fn f() { (0, 1, self.patch) }",
        "const A: (u64, u64, u64) = (1, 0, 2);",
        "const A: &str = \"(0, 1, 5)\";",
        "// (0, 1, 5)\nfn f() {}",
        "const A: (u64, u64) = (0, 1);",
        "const A: [u64; 3] = [0, 1, 5];",
        "fn f() { at_least((0, 9, 123)) }",
    ] {
        assert_eq!(census(clean)?, Vec::<String>::new(), "{clean}");
    }
    assert!(census("fn f( {").is_err());
    Ok(())
}

#[test]
fn census_walks_every_rs_path() -> TestResult {
    let scratch = ScratchDir::new(std::env::temp_dir().join(format!("helper-gate-census-{}", std::process::id())));
    for relative in ["a b/tap gate.rs", "caf\u{e9}/\u{3b4}.rs", "plain/ok.rs"] {
        let path = scratch.path().join(relative);
        fs::create_dir_all(path.parent().ok_or("no parent")?)?;
        fs::write(&path, if relative.starts_with("plain") { "fn f() {}\n" } else { "const A: (u64, u64, u64) = (0, 1, 5);\n" })?;
    }
    let hits = tree_census(scratch.path())?;
    assert_eq!(hits.len(), 2, "{hits:?}");
    assert!(hits.iter().any(|hit| hit.contains("tap gate.rs")));
    assert!(hits.iter().any(|hit| hit.contains("\u{3b4}.rs")));
    Ok(())
}

#[test]
fn no_version_tuple_is_left_in_crate_sources() -> TestResult {
    let mut hits = Vec::new();
    for entry in fs::read_dir(root().join("crates"))? {
        let src = entry?.path().join("src");
        if src.is_dir() {
            hits.extend(tree_census(&src)?);
        }
    }
    assert_eq!(hits, Vec::<String>::new());
    Ok(())
}
