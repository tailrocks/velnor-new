// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const GROUPED: [&str; 4] = ["--manifest-path", "Cargo.toml", "--all", "--check"];

fn formatted_partial(arguments: &[&str]) -> Result<Repo, Box<dyn std::error::Error>> {
    let repo = fixture_workspace()?;
    let formatter = toolchain_binary("cargo-fmt")?;
    let bin = std::path::Path::new(&formatter)
        .parent()
        .ok_or("toolchain bin")?;
    let inherited_path = std::env::var_os("PATH").unwrap_or_default();
    let paths = std::iter::once(bin.to_path_buf()).chain(std::env::split_paths(&inherited_path));
    let mut format = command(&repo, "push", "2");
    prepare_cargo(&repo, &mut format, &formatter)?;
    succeed(
        format
            .env("PATH", std::env::join_paths(paths)?)
            .env_remove("CARGO_TARGET_DIR")
            .args(arguments),
    )?;
    let mut check = command(&repo, "push", "2");
    cargo_args(&repo, &mut check, &toolchain_binary("cargo")?);
    check_args(&mut check, &["-p", "demo", "--all-targets"]);
    succeed(&mut check)?;
    Ok(repo)
}

fn fixture_records(repo: &Repo) -> Result<Vec<serde_json::Value>, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(repo.root().join("run-temp/velnor-invocations.jsonl"))?;
    Ok(text
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?)
}

fn write_records(repo: &Repo, records: &[serde_json::Value]) -> ResultTest {
    let lines = records
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()?;
    fs::write(
        repo.root().join("run-temp/velnor-invocations.jsonl"),
        format!("{}\n", lines.join("\n")),
    )?;
    Ok(())
}

#[test]
fn targetless_formatter_does_not_discard_real_cargo_graph_evidence() -> ResultTest {
    assert_formatter_keeps_graph_evidence(&["--all", "--check"])
}

#[test]
fn a_grouped_workspace_formatter_does_not_discard_real_cargo_graph_evidence() -> ResultTest {
    assert_formatter_keeps_graph_evidence(&GROUPED)
}

fn assert_formatter_keeps_graph_evidence(arguments: &[&str]) -> ResultTest {
    let repo = formatted_partial(arguments)?;
    let records = fixture_records(&repo)?;
    assert_eq!(records.len(), 2);
    assert!(records[0]["target_directory"].is_null());
    assert!(records[1]["target_directory"].is_string());
    save(&repo, "push", "2")?;
    assert!(
        repo.root()
            .join("target/.velnor/producer-graph.json")
            .is_file()
    );
    restore(&repo, "schedule", "3")?;
    cargo_check(&repo, "schedule", "3", &["--workspace"])?;
    let metrics = report_schedule(&repo, "schedule", "3", "2")?;
    assert!(
        metrics
            .invocations
            .iter()
            .flat_map(|inv| &inv.compilations)
            .any(|event| event.package == "other"
                && event.graph_coverage == velnor_ci::telemetry::GraphCoverage::NewUnit)
    );
    assert!(velnor_ci::report::check(&[metrics]).is_ok());
    Ok(())
}

#[test]
fn unbound_compilation_record_prevents_a_producer_graph() -> ResultTest {
    let repo = partial_cache()?;
    let mut check = command(&repo, "push", "2");
    cargo_args(&repo, &mut check, &toolchain_binary("cargo")?);
    check_args(&mut check, &["--workspace"]);
    succeed(&mut check)?;
    save(&repo, "push", "2")?;
    let graph = repo.root().join("target/.velnor/producer-graph.json");
    assert!(graph.is_file());
    let mut records = fixture_records(&repo)?;
    assert_eq!(records.len(), 2);
    assert!(records[0]["target_directory"].is_string());
    assert!(records[1]["target_directory"].is_string());
    records[1]["target_directory"] = serde_json::Value::Null;
    write_records(&repo, &records)?;
    save(&repo, "push", "2")?;
    assert!(!graph.exists());
    Ok(())
}

#[test]
fn formatter_record_with_a_build_artifact_prevents_a_producer_graph() -> ResultTest {
    let repo = formatted_partial(&GROUPED)?;
    let mut records = fixture_records(&repo)?;
    assert_eq!(records.len(), 2);
    let artifact = records[1]["artifacts"]
        .get(0)
        .ok_or("real compiler artifact")?
        .clone();
    records[0]["artifacts"] = json!([artifact]);
    write_records(&repo, &records)?;
    save(&repo, "push", "2")?;
    assert!(
        !repo
            .root()
            .join("target/.velnor/producer-graph.json")
            .exists()
    );
    Ok(())
}

#[test]
fn a_targetless_record_outside_the_generated_formatter_forms_prevents_a_producer_graph()
-> ResultTest {
    let repo = formatted_partial(&GROUPED)?;
    let graph = repo.root().join("target/.velnor/producer-graph.json");
    let mut records = fixture_records(&repo)?;
    for argv in [
        &[
            "cargo",
            "build",
            "--manifest-path",
            "Cargo.toml",
            "--all",
            "--check",
        ][..],
        &["cargo-fmt", "--manifest-path", "Cargo.toml", "--all"],
        &[
            "cargo-fmt",
            "--manifest-path",
            "other.toml",
            "--all",
            "--check",
        ],
        &["cargo-fmt", "--manifest-path", "--all", "--check"],
        &["cargo-fmt", "--all", "--check", "--", "--emit=files"],
        &[
            "cargo-fmt",
            "--config-path",
            "Cargo.toml",
            "--all",
            "--check",
        ],
    ] {
        records[0]["argv"] = json!(argv);
        write_records(&repo, &records)?;
        save(&repo, "push", "2")?;
        assert!(!graph.exists(), "{argv:?}");
    }
    Ok(())
}
