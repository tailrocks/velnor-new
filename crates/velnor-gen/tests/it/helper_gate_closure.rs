// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::Path;

use velnor_test_support::ScratchDir;

use crate::helper_gate_census::{construction_census, workspace_census};

type TestResult = Result<(), Box<dyn Error>>;

const ELSEWHERE: &str = "crates/velnor-rust/src/report.rs";

const REMOVED: [&str; 2] = [
    "fn f(v: &HelperVersion) -> bool { v.at_least_tool_version(0, 9, 123) }",
    "fn f() { let _ = HelperVersion::at_least_tool_version; }",
];

const ROGUE: [&str; 12] = [
    "fn f() { x.at_least(HelperGate::named(\"CARRY_VERDICT_HELPER\", 1)); }",
    "const G: HelperGate = HelperGate::config(\"rust-ci\", \"k\", None, false, 1);",
    "fn f(g: HelperGate) -> HelperGate { g.scoped(\"a\") }",
    "fn f(g: HelperGate) -> HelperGate { g.via(\"0123456\") }",
    "use velnor_model::helper_gate::HelperGate as G;\nconst A: G = G::named(\"X\", 1);",
    "type G = HelperGate;\nconst A: G = G::named(\"X\", 1);",
    "const A: u8 = velnor_model::helper_gate::HelperGate::config(\"a\", \"b\", None, false, 1);",
    "use velnor_model::helper_gate::HelperGate::{config as cfg};",
    "use velnor_model::helper_gate::HelperGate::{self as G, named};",
    "use velnor_model::helper_gate::{HelperGate, HelperGate::via};",
    "impl Other { fn f() -> HelperGate { Self::named(\"X\", 1) } }",
    "mod m { pub(crate) fn f() { let _ = crate::helper_gate::HelperGate::scoped; } }",
];

const ALLOWED: [&str; 5] = [
    "crates/velnor-model/src/helper_gates.rs",
    "crates/velnor-model/src/helper_gate.rs",
    "crates/velnor-model/src/key_gates/mod.rs",
    "crates/velnor-model/src/key_gates/rust_ci.rs",
    "crates/velnor-model/src/key_gates/release.rs",
];

#[test]
fn a_gate_built_outside_the_registry_is_found_in_every_spelling() -> TestResult {
    for fixture in ROGUE.into_iter().chain(REMOVED) {
        let hits = construction_census(ELSEWHERE, fixture)?;
        assert!(
            !hits.is_empty() && hits.iter().all(|hit| hit.starts_with(ELSEWHERE)),
            "{fixture}: {hits:?}"
        );
    }
    Ok(())
}

#[test]
fn the_exact_call_site_the_review_used_is_named() -> TestResult {
    let hits = construction_census(
        ELSEWHERE,
        "fn f() { x.at_least(HelperGate::named(\"CARRY_VERDICT_HELPER\", 1)); }",
    )?;
    assert_eq!(hits, [format!("{ELSEWHERE}: HelperGate::named")]);
    Ok(())
}

#[test]
fn the_registry_files_may_build_gates() -> TestResult {
    for fixture in REMOVED {
        assert!(!construction_census(ALLOWED[0], fixture)?.is_empty(), "{fixture}");
    }
    for path in ALLOWED {
        for fixture in ROGUE {
            assert_eq!(
                construction_census(path, fixture)?,
                Vec::<String>::new(),
                "{path}: {fixture}"
            );
        }
    }
    Ok(())
}

#[test]
fn reading_a_gate_is_not_building_one() -> TestResult {
    for clean in [
        "fn f(g: HelperGate) -> u64 { g.patch() }",
        "use velnor_model::helper_gate::HelperGate;",
        "use velnor_model::helper_gates::{CARRY_VERDICT_HELPER, PRIVATE_SOURCES_HELPER};",
        "fn f(v: &HelperVersion) -> bool { v.at_least(CARRY_VERDICT_HELPER) }",
        "// HelperGate::named(\"X\", 1)\nfn f() {}",
        "const S: &str = \"HelperGate::named\";",
        "fn f(a: Other) { a.named(); a.config(); }",
    ] {
        assert_eq!(construction_census(ELSEWHERE, clean)?, Vec::<String>::new(), "{clean}");
    }
    assert!(construction_census(ELSEWHERE, "fn f( {").is_err());
    Ok(())
}

#[test]
fn every_cargo_target_of_every_member_is_walked() -> TestResult {
    let scratch = ScratchDir::new(
        std::env::temp_dir().join(format!("helper-gate-closure-{}", std::process::id())),
    );
    let rogue = "fn f() { let _ = HelperGate::named(\"X\", 1); }\n";
    fs::write(
        scratch.path().join("Cargo.toml"),
        "[workspace]\nmembers = [\"crates/a\", \"crates/b c\"]\n",
    )?;
    for member in ["crates/a", "crates/b c"] {
        for target in ["src/lib.rs", "tests/it/main.rs", "benches/speed.rs", "examples/demo.rs", "build.rs"] {
            let path = scratch.path().join(member).join(target);
            fs::create_dir_all(path.parent().ok_or("no parent")?)?;
            fs::write(&path, rogue)?;
        }
    }
    let other = scratch.path().join("crates/not-a-member/src/lib.rs");
    fs::create_dir_all(other.parent().ok_or("no parent")?)?;
    fs::write(&other, rogue)?;
    let hits = workspace_census(scratch.path())?;
    assert_eq!(hits.len(), 10, "{hits:?}");
    for target in ["src/lib.rs", "tests/it/main.rs", "benches/speed.rs", "examples/demo.rs", "build.rs"] {
        assert!(hits.iter().any(|hit| hit.starts_with(&format!("crates/b c/{target}"))), "{target}: {hits:?}");
    }
    assert!(hits.iter().all(|hit| !hit.contains("not-a-member")), "{hits:?}");
    Ok(())
}

#[test]
fn no_gate_is_built_outside_the_registry_anywhere_in_the_workspace() -> TestResult {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    assert_eq!(workspace_census(&root)?, Vec::<String>::new());
    Ok(())
}
