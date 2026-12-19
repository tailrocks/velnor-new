// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::provenance_run_boundary::toolchain_binary;
use super::*;
use velnor_ci::report::waste;

fn fixture_workspace() -> Result<Repo, Box<dyn std::error::Error>> {
    let repo = fixture("schedule-coverage")?;
    repo.write_all(&[
        ("Cargo.toml", "[package]\nname='demo'\nversion='0.1.0'\nedition='2024'\n[workspace]\nmembers=['other']\nresolver='2'\n"),
        ("other/Cargo.toml", "[package]\nname='other'\nversion='0.1.0'\nedition='2024'\n"),
        ("other/src/lib.rs", "pub fn value() {}\n"),
        ("Cargo.lock", "version = 4\n[[package]]\nname='demo'\nversion='0.1.0'\n[[package]]\nname='other'\nversion='0.1.0'\n"),
    ]);
    velnor_gen::io::write_metadata(repo.root())?;
    repo.git(&["add", "--all"]);
    repo.git(&[
        "-c",
        "user.name=Test",
        "-c",
        "user.email=test@example.invalid",
        "commit",
        "-qm",
        "fixture",
    ]);
    fs::create_dir_all(repo.root().join("run-temp"))?;
    Ok(repo)
}

fn head(repo: &Repo) -> Result<String, Box<dyn std::error::Error>> {
    let output = Command::new("git")
        .current_dir(repo.root())
        .args(["rev-parse", "HEAD"])
        .output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(String::from_utf8(output.stdout)?.trim().to_owned())
}

fn command(repo: &Repo, event: &str, run: &str) -> Command {
    let mut process = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    process
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root().join("run-temp"))
        .env("GITHUB_JOB", "rust")
        .env("GITHUB_EVENT_NAME", event)
        .env("GITHUB_REF", "refs/heads/main")
        .env("GITHUB_RUN_ID", run)
        .env("VELNOR_REPORT_DEFAULT_BRANCH", "main")
        .env("CARGO_TERM_COLOR", "never")
        .env("CARGO_INCREMENTAL", "0")
        .env("CARGO_HOME", repo.root().join("cargo-home"))
        .env("HOME", repo.root())
        .env_remove("GITHUB_TOKEN")
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("RUSTC_WRAPPER");
    process
}

fn succeed(process: &mut Command) -> Result<Output, Box<dyn std::error::Error>> {
    let output = process.output()?;
    assert!(output.status.success(), "{output:?}");
    Ok(output)
}

fn cargo_check(repo: &Repo, event: &str, run: &str, selection: &[&str]) -> ResultTest {
    cargo_check_with_flags(repo, event, run, selection, None)
}

fn cargo_check_with_flags(
    repo: &Repo,
    event: &str,
    run: &str,
    selection: &[&str],
    flags: Option<&str>,
) -> ResultTest {
    for file in ["velnor-run.log", "velnor-invocations.jsonl"] {
        fs::write(repo.root().join("run-temp").join(file), "")?;
    }
    let cargo = toolchain_binary("cargo")?;
    let mut process = command(repo, event, run);
    process.env("CARGO_TARGET_DIR", repo.root().join("target"));
    if let Some(flags) = flags {
        process.env("RUSTFLAGS", flags);
    }
    process
        .args([
            "run",
            "--",
            &cargo,
            "check",
            "--locked",
            "--offline",
            "--message-format=json-render-diagnostics",
        ])
        .args(selection);
    succeed(&mut process)?;
    Ok(())
}

fn save(repo: &Repo, event: &str, run: &str) -> ResultTest {
    succeed(command(repo, event, run).args(["inputs", "save"]))?;
    let output =
        succeed(command(repo, event, run).args(["cache", "decide", "--target-dir", "target"]))?;
    assert!(
        String::from_utf8_lossy(&output.stdout).contains("saving"),
        "{output:?}"
    );
    Ok(())
}

fn restore(repo: &Repo, event: &str, run: &str) -> ResultTest {
    succeed(command(repo, event, run).args(["inputs", "restore"]))?;
    Ok(())
}

fn report_schedule(
    repo: &Repo,
    event: &str,
    run: &str,
    producer: &str,
) -> Result<LaneMetrics, Box<dyn std::error::Error>> {
    report_with_key(
        repo,
        event,
        run,
        &format!("target-{}-{producer}", head(repo)?),
    )
}

fn report_with_key(
    repo: &Repo,
    event: &str,
    run: &str,
    key: &str,
) -> Result<LaneMetrics, Box<dyn std::error::Error>> {
    report_with_command(repo, &mut command(repo, event, run), key)
}

fn report_with_command(
    repo: &Repo,
    process: &mut Command,
    key: &str,
) -> Result<LaneMetrics, Box<dyn std::error::Error>> {
    let plans = json!([{"family":"target","root":".","restore_step":"restore","save_step":"save"}]);
    let steps = json!({"restore":{"outcome":"success","outputs":{"cache-primary-key":"new-key","cache-matched-key":key,"cache-hit":"false"}}});
    succeed(
        process
            .arg("report")
            .env("VELNOR_REPORT_CACHES", plans.to_string())
            .env("VELNOR_REPORT_STEPS", steps.to_string()),
    )?;
    let metrics: LaneMetrics =
        serde_json::from_slice(&fs::read(repo.root().join("run-temp/ci-metrics.json"))?)?;
    assert!(metrics.caches[0].usable_same_lock);
    assert!(
        metrics.verification_errors.is_empty(),
        "{:?}",
        metrics.verification_errors
    );
    Ok(metrics)
}

fn partial_cache() -> Result<Repo, Box<dyn std::error::Error>> {
    let repo = fixture_workspace()?;
    cargo_check(&repo, "schedule", "1", &["--workspace"])?;
    save(&repo, "schedule", "1")?;
    restore(&repo, "push", "2")?;
    cargo_check(&repo, "push", "2", &["-p", "demo", "--all-targets"])?;
    save(&repo, "push", "2")?;
    assert!(
        repo.root()
            .join("target/.velnor/producer-graph.json")
            .is_file()
    );
    Ok(repo)
}

fn assert_waste(metrics: &LaneMetrics, package: &str) {
    let message = format!(".: {package} v0.1.0 compiled despite usable restored inputs");
    assert!(
        waste(metrics).iter().any(|line| line == &message),
        "{:?}",
        waste(metrics)
    );
}

fn remove_package_units(repo: &Repo, package: &str) -> ResultTest {
    let target = repo.root().join("target").canonicalize()?;
    let raw = fs::read_to_string(repo.root().join("run-temp/velnor-invocations.jsonl"))?;
    let mut removed = false;
    for line in raw.lines() {
        let invocation: velnor_ci::telemetry::Invocation = serde_json::from_str(line)?;
        for artifact in invocation.artifacts {
            if velnor_ci::cargo_package::PackageIdentity::parse(&artifact.package_id)
                .is_none_or(|identity| identity.name != package)
            {
                continue;
            }
            for file in artifact.filenames {
                let Some(hash) = velnor_ci::cache_prune::artifact_hash(&file) else {
                    continue;
                };
                let path = std::path::Path::new(&file);
                let Some(parent) = path.parent() else {
                    continue;
                };
                let unit = if parent.ends_with("out") {
                    parent
                        .parent()
                        .filter(|unit| unit.ends_with(hash))
                        .map(std::path::Path::to_path_buf)
                } else if parent.ends_with("deps") {
                    parent.parent().map(|profile| {
                        profile
                            .join(".fingerprint")
                            .join(format!("{package}-{hash}"))
                    })
                } else {
                    None
                };
                if let Some(unit) = unit
                    && unit.exists()
                {
                    assert!(
                        unit.canonicalize()?.starts_with(&target),
                        "{}",
                        unit.display()
                    );
                    fs::remove_dir_all(unit)?;
                    removed = true;
                }
            }
        }
    }
    assert!(removed, "no reported unit of {package} was removed");
    Ok(())
}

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
    assert!(waste(&metrics).is_empty());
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
    cargo_check_with_flags(
        &repo,
        "schedule",
        "3",
        &["-p", "demo", "--all-targets"],
        Some("--cfg graph_changed"),
    )?;
    assert_waste(&report_schedule(&repo, "schedule", "3", "2")?, "demo");
    cargo_check_with_flags(
        &repo,
        "schedule",
        "3",
        &["--workspace"],
        Some("--cfg graph_changed_again"),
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

fn captured(repo: &Repo) -> Result<velnor_ci::telemetry::Invocation, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(repo.root().join("run-temp/velnor-invocations.jsonl"))?;
    Ok(serde_json::from_str(text.trim())?)
}

fn hashes(
    invocation: &velnor_ci::telemetry::Invocation,
    package: &str,
) -> std::collections::BTreeSet<String> {
    invocation
        .artifacts
        .iter()
        .filter(|artifact| {
            velnor_ci::cargo_package::PackageIdentity::parse(&artifact.package_id)
                .is_some_and(|identity| identity.name == package)
        })
        .flat_map(|artifact| &artifact.filenames)
        .filter_map(|file| velnor_ci::cache_prune::artifact_hash(file))
        .map(str::to_owned)
        .collect()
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
