// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

type ResultTest = Result<(), Box<dyn std::error::Error>>;

#[test]
fn archive_nextest_progress_is_not_a_duplicate_compilation() -> ResultTest {
    let repo = fixture("report-archive-nextest-progress")?;
    restore(&repo);
    let root = fs::canonicalize(repo.root())?;
    let repeated = event(&repo, "Compiling", "demo", "0.1.0", true);
    let mut invocation = crate::report::lane()["invocations"][0].clone();
    invocation["argv"] = json!([
        "cargo-nextest",
        "nextest",
        "run",
        "--archive-file",
        "tests.tar.zst"
    ]);
    invocation["root"] = json!(root);
    invocation["compilations"] = json!([]);
    invocation["artifacts"] = json!([]);
    invocation["progress"] = json!([repeated.clone(), repeated.clone(), repeated]);
    fs::write(repo.root().join(INVOCATIONS), format!("{invocation}\n"))?;
    let metrics = super::super::report(
        &repo,
        &cache(),
        r#"{"restore":{"outcome":"success","outputs":{"cache-primary-key":"key","cache-matched-key":"key","cache-hit":"true"}}}"#,
    )?;
    let findings = velnor_ci::report::check(std::slice::from_ref(&metrics))
        .err()
        .map_or_else(String::new, |error| error.to_string());
    assert!(
        !findings.contains("demo v0.1.0 compiled 3 times"),
        "{findings}"
    );
    Ok(())
}

#[test]
fn direct_cargo_nextest_archive_run_is_not_a_duplicate_compilation() -> ResultTest {
    archive_run_is_not_a_duplicate_compilation(json!([
        "cargo-nextest",
        "run",
        "--archive-file",
        "tests.tar.zst"
    ]))
}

#[test]
fn cargo_nextest_archive_run_with_equals_option_is_not_a_duplicate_compilation() -> ResultTest {
    archive_run_is_not_a_duplicate_compilation(json!([
        "/usr/bin/cargo-nextest",
        "run",
        "--archive-file=tests.tar.zst"
    ]))
}

fn archive_run_is_not_a_duplicate_compilation(argv: serde_json::Value) -> ResultTest {
    let repo = fixture("report-archive-nextest-progress")?;
    restore(&repo);
    let root = fs::canonicalize(repo.root())?;
    let repeated = event(&repo, "Compiling", "demo", "0.1.0", true);
    let mut invocation = crate::report::lane()["invocations"][0].clone();
    invocation["argv"] = argv;
    invocation["root"] = json!(root);
    invocation["compilations"] = json!([]);
    invocation["artifacts"] = json!([]);
    invocation["progress"] = json!([repeated.clone(), repeated.clone(), repeated]);
    fs::write(repo.root().join(INVOCATIONS), format!("{invocation}\n"))?;
    let metrics = super::super::report(
        &repo,
        &cache(),
        r#"{"restore":{"outcome":"success","outputs":{"cache-primary-key":"key","cache-matched-key":"key","cache-hit":"true"}}}"#,
    )?;
    let findings = velnor_ci::report::check(std::slice::from_ref(&metrics))
        .err()
        .map_or_else(String::new, |error| error.to_string());
    assert!(
        !findings.contains("demo v0.1.0 compiled 3 times"),
        "{findings}"
    );
    Ok(())
}

#[test]
fn building_invocation_fallback_progress_still_reports_repeated_compiles() -> ResultTest {
    let repo = fixture("report-building-progress-repeats")?;
    restore(&repo);
    let root = fs::canonicalize(repo.root())?;
    let repeated = event(&repo, "Compiling", "demo", "0.1.0", true);
    let mut invocation = crate::report::lane()["invocations"][0].clone();
    invocation["argv"] = json!(["cargo", "test", "--no-run"]);
    invocation["root"] = json!(root);
    invocation["compilations"] = json!([]);
    invocation["artifacts"] = json!([]);
    invocation["progress"] = json!([repeated.clone(), repeated.clone(), repeated]);
    fs::write(repo.root().join(INVOCATIONS), format!("{invocation}\n"))?;
    let metrics = super::super::report(
        &repo,
        &cache(),
        r#"{"restore":{"outcome":"success","outputs":{"cache-primary-key":"key","cache-matched-key":"key","cache-hit":"true"}}}"#,
    )?;
    let findings = velnor_ci::report::check(std::slice::from_ref(&metrics))
        .expect_err("repeated fallback compilations must fail the cache report");
    assert!(
        findings
            .to_string()
            .contains("demo v0.1.0 compiled 3 times"),
        "{findings}"
    );
    Ok(())
}

#[test]
fn repeated_artifact_backed_compiles_still_report() -> ResultTest {
    let repo = fixture("report-repeated-artifact-compiles")?;
    restore(&repo);
    let root = fs::canonicalize(repo.root())?;
    let artifact = artifact(
        &repo,
        "demo",
        "lib",
        "target/debug/deps/libdemo-hash.rmeta",
        false,
        false,
    )?;
    let mut invocation = crate::report::lane()["invocations"][0].clone();
    invocation["argv"] = json!(["cargo", "build"]);
    invocation["root"] = json!(root);
    invocation["compilations"] = json!([]);
    invocation["progress"] = json!([]);
    invocation["artifacts"] = json!([artifact.clone(), artifact.clone(), artifact]);
    fs::write(repo.root().join(INVOCATIONS), format!("{invocation}\n"))?;
    let metrics = super::super::report(
        &repo,
        &cache(),
        r#"{"restore":{"outcome":"success","outputs":{"cache-primary-key":"key","cache-matched-key":"key","cache-hit":"true"}}}"#,
    )?;
    let findings = velnor_ci::report::check(std::slice::from_ref(&metrics))
        .expect_err("repeated artifact compilations must fail the cache report");
    assert!(
        findings
            .to_string()
            .contains("demo: identical observed compilation unit executed 3 times"),
        "{findings}"
    );
    Ok(())
}
