// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

#[test]
fn full_schedule_after_partial_push_does_not_report_new_graph_units_as_waste() -> ResultTest {
    let repo = partial_cache()?;
    restore(&repo, "schedule", "3")?;
    cargo_check(&repo, "schedule", "3", &["--workspace"])?;
    let metrics = report_schedule(&repo, "schedule", "3", "2")?;
    assert!(
        metrics
            .invocations
            .iter()
            .flat_map(|inv| &inv.compilations)
            .any(|event| event.package == "other"
                && event.unchanged
                && event.graph_coverage == velnor_ci::telemetry::GraphCoverage::NewUnit)
    );
    assert_eq!(waste(&metrics), Vec::<String>::new());
    assert!(velnor_ci::report::check(std::slice::from_ref(&metrics)).is_ok());
    assert!(
        velnor_ci::report::restore_notices(&[metrics])
            .contains("other v0.1.0 compiled because the saved run used a different Cargo graph")
    );

    assert_waste(&report_schedule(&repo, "pull_request", "3", "2")?, "other");
    assert_waste(&report_schedule(&repo, "schedule", "3", "99")?, "other");
    let wrong_head = format!("target-{}-2", "a".repeat(40));
    assert_waste(
        &report_with_key(&repo, "schedule", "3", &wrong_head)?,
        "other",
    );

    let graph = repo
        .root()
        .join("target/.velnor/restored-producer-graph.json");
    let evidence = fs::read(&graph)?;
    fs::remove_file(&graph)?;
    assert_waste(&report_schedule(&repo, "schedule", "3", "2")?, "other");
    fs::write(&graph, "corrupt")?;
    let corrupted = report_schedule(&repo, "schedule", "3", "2")?;
    assert_waste(&corrupted, "other");
    assert!(
        corrupted
            .invocations
            .iter()
            .all(|inv| inv.restored_manifest == Some(velnor_ci::restored_units::Manifest::Present))
    );
    fs::write(graph, evidence)?;

    save(&repo, "schedule", "3")?;
    restore(&repo, "schedule", "4")?;
    cargo_check(&repo, "schedule", "4", &["--workspace"])?;
    let warm = report_schedule(&repo, "schedule", "4", "3")?;
    assert!(
        warm.invocations
            .iter()
            .all(|inv| inv.compilations.is_empty())
    );
    assert_eq!(waste(&warm), Vec::<String>::new());
    assert!(!velnor_ci::report::restore_notices(&[warm]).contains("different Cargo graph"));
    Ok(())
}

#[test]
fn a_previously_used_unit_is_waste_even_when_the_schedule_expands_the_graph() -> ResultTest {
    let repo = partial_cache()?;
    remove_package_units(&repo, "demo")?;
    restore(&repo, "schedule", "3")?;
    cargo_check(&repo, "schedule", "3", &["--workspace"])?;
    let metrics = report_schedule(&repo, "schedule", "3", "2")?;
    assert_waste(&metrics, "demo");
    assert_eq!(waste(&metrics).len(), 1, "{:?}", waste(&metrics));
    assert!(
        metrics
            .invocations
            .iter()
            .flat_map(|inv| &inv.compilations)
            .any(|event| event.package == "other"
                && event.graph_coverage == velnor_ci::telemetry::GraphCoverage::NewUnit)
    );
    Ok(())
}

fn expanded_graph() -> Result<Repo, Box<dyn std::error::Error>> {
    let repo = partial_cache()?;
    restore(&repo, "schedule", "3")?;
    cargo_check(&repo, "schedule", "3", &["--workspace"])?;
    Ok(repo)
}

#[test]
fn a_schedule_on_another_branch_reports_waste() -> ResultTest {
    let repo = expanded_graph()?;
    let metrics = report_with_command(
        &repo,
        command(&repo, "schedule", "3").env("GITHUB_REF", "refs/heads/other"),
        &format!("target-{}-2", head(&repo)?),
    )?;
    assert_waste(&metrics, "other");
    assert!(velnor_ci::report::check(&[metrics]).is_err());
    Ok(())
}

#[test]
fn a_parseable_graph_with_a_mismatched_digest_reports_waste() -> ResultTest {
    let repo = expanded_graph()?;
    let graph = repo
        .root()
        .join("target/.velnor/restored-producer-graph.json");
    let mut record: serde_json::Value = serde_json::from_slice(&fs::read(&graph)?)?;
    let units = record["graph"]["units"]
        .as_array_mut()
        .ok_or("graph units")?;
    let unrelated_unit = json!("0000000000000000");
    assert!(!units.contains(&unrelated_unit));
    assert!(!hashes(&captured(&repo)?, "other").contains("0000000000000000"));
    units.push(unrelated_unit);
    fs::write(graph, serde_json::to_vec(&record)?)?;

    let metrics = report_schedule(&repo, "schedule", "3", "2")?;
    assert_waste(&metrics, "other");
    assert!(velnor_ci::report::check(&[metrics]).is_err());
    Ok(())
}

#[test]
fn a_manual_full_run_recognizes_a_new_graph_unit() -> ResultTest {
    let repo = expanded_graph()?;
    let metrics = report_schedule(&repo, "workflow_dispatch", "3", "2")?;
    assert!(
        metrics
            .invocations
            .iter()
            .flat_map(|inv| &inv.compilations)
            .any(|event| event.package == "other"
                && event.graph_coverage == velnor_ci::telemetry::GraphCoverage::NewUnit)
    );
    assert_eq!(waste(&metrics), Vec::<String>::new());
    assert!(velnor_ci::report::check(&[metrics]).is_ok());
    Ok(())
}

#[test]
fn a_command_already_run_by_the_producer_cannot_use_the_new_graph_exemption() -> ResultTest {
    let repo = partial_cache()?;
    remove_package_units(&repo, "demo")?;
    restore(&repo, "schedule", "3")?;
    cargo_check(&repo, "schedule", "3", &["-p", "demo", "--all-targets"])?;
    let metrics = report_schedule(&repo, "schedule", "3", "2")?;
    assert_waste(&metrics, "demo");
    cargo_check_with_setting(
        &repo,
        "schedule",
        "3",
        &["-p", "demo", "--all-targets"],
        Some(("RUSTFLAGS", "--cfg graph_changed")),
    )?;
    assert_waste(&report_schedule(&repo, "schedule", "3", "2")?, "demo");
    cargo_check_with_setting(
        &repo,
        "schedule",
        "3",
        &["--workspace"],
        Some(("RUSTFLAGS", "--cfg graph_changed_again")),
    )?;
    assert_waste(&report_schedule(&repo, "schedule", "3", "2")?, "other");

    let records = repo.root().join("run-temp/velnor-invocations.jsonl");
    let mut invocations: Vec<serde_json::Value> = fs::read_to_string(&records)?
        .lines()
        .map(serde_json::from_str)
        .collect::<Result<_, _>>()?;
    for invocation in &mut invocations {
        invocation["capture_complete"] = json!(false);
    }
    let lines = invocations
        .iter()
        .map(serde_json::to_string)
        .collect::<Result<Vec<_>, _>>()?;
    fs::write(records, format!("{}\n", lines.join("\n")))?;
    save(&repo, "schedule", "3")?;
    assert!(
        !repo
            .root()
            .join("target/.velnor/producer-graph.json")
            .exists()
    );
    Ok(())
}

#[test]
fn linked_target_restores_without_new_graph_evidence() -> ResultTest {
    let repo = partial_cache()?;
    fs::rename(
        repo.root().join("target"),
        repo.root().join("physical-target"),
    )?;
    symlink(
        repo.root().join("physical-target"),
        repo.root().join("target"),
    )?;
    restore(&repo, "schedule", "3")?;
    assert!(repo.root().join("target/.velnor/inputs.tsv").is_file());
    assert!(
        !repo
            .root()
            .join("target/.velnor/restored-producer-graph.json")
            .exists()
    );
    cargo_check(&repo, "schedule", "3", &["--workspace"])?;
    assert_waste(&report_schedule(&repo, "schedule", "3", "2")?, "other");
    Ok(())
}

#[test]
fn changed_unit_hash_from_the_same_command_without_an_environment_change_is_waste() -> ResultTest {
    let repo = partial_cache()?;
    let producer = captured(&repo)?;
    let producer_hashes = hashes(&producer, "demo");
    assert!(!producer_hashes.is_empty());
    restore(&repo, "schedule", "3")?;
    fs::write(
        repo.root().join("cargo-home/config.toml"),
        "[profile.dev]\nopt-level = 1\n",
    )?;
    cargo_check(&repo, "schedule", "3", &["-p", "demo", "--all-targets"])?;
    let consumer = captured(&repo)?;
    let consumer_hashes = hashes(&consumer, "demo");
    assert_eq!(consumer.argv, producer.argv);
    assert_eq!(consumer.execution, producer.execution);
    assert!(!consumer_hashes.is_empty());
    assert!(producer_hashes.is_disjoint(&consumer_hashes));
    assert_waste(&report_schedule(&repo, "schedule", "3", "2")?, "demo");
    Ok(())
}

#[test]
fn one_compilation_with_both_new_and_previously_used_artifacts_is_waste() -> ResultTest {
    let repo = fixture_workspace()?;
    cargo_check(&repo, "push", "2", &["-p", "demo"])?;
    save(&repo, "push", "2")?;
    let producer = captured(&repo)?;
    let producer_hashes = hashes(&producer, "demo");
    remove_package_units(&repo, "demo")?;
    restore(&repo, "schedule", "3")?;
    cargo_check(&repo, "schedule", "3", &["-p", "demo", "--all-targets"])?;
    let consumer = captured(&repo)?;
    let consumer_hashes = hashes(&consumer, "demo");
    assert_ne!(producer.argv, consumer.argv);
    assert!(
        producer_hashes
            .intersection(&consumer_hashes)
            .next()
            .is_some()
    );
    assert!(
        consumer_hashes
            .difference(&producer_hashes)
            .next()
            .is_some()
    );
    let metrics = report_schedule(&repo, "schedule", "3", "2")?;
    assert_waste(&metrics, "demo");
    Ok(())
}
