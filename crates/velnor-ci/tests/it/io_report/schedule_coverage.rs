// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::provenance_run_boundary::toolchain_binary;
use super::*;
use velnor_ci::report::waste;
use velnor_ci::telemetry::Invocation;

mod command_changes;
mod dependency_excuses;
mod graph_units;
mod producer_records;

fn fixture_workspace() -> Result<Repo, Box<dyn std::error::Error>> {
    let repo = fixture("schedule-coverage")?;
    repo.write_all(&[
        ("Cargo.toml", "[package]\nname='demo'\nversion='0.1.0'\nedition='2024'\n[workspace]\nmembers=['other']\nresolver='2'\n"),
        ("other/Cargo.toml", "[package]\nname='other'\nversion='0.1.0'\nedition='2024'\n"),
        ("other/src/lib.rs", "pub fn value() {}\n"),
        ("Cargo.lock", "version = 4\n[[package]]\nname='demo'\nversion='0.1.0'\n[[package]]\nname='other'\nversion='0.1.0'\n"),
    ]);
    commit_workspace(&repo)?;
    fs::create_dir_all(repo.root().join("run-temp"))?;
    Ok(repo)
}

fn commit_workspace(repo: &Repo) -> ResultTest {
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
    Ok(())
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
        .env_clear()
        .current_dir(repo.root())
        .env("PATH", std::env::var_os("PATH").unwrap_or_default())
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
        .env(
            velnor_ci::setup::RUSTUP_AUTO_INSTALL.0,
            velnor_ci::setup::RUSTUP_AUTO_INSTALL.1,
        );
    for setting in ["RUSTUP_HOME", "RUSTUP_TOOLCHAIN"] {
        if let Some(value) = std::env::var_os(setting) {
            process.env(setting, value);
        }
    }
    velnor_test_support::isolate_mise(&mut process, repo.root());
    process
}

fn succeed(process: &mut Command) -> Result<Output, Box<dyn std::error::Error>> {
    let output = process.output()?;
    velnor_test_support::assert_no_temporary_mise_links();
    assert!(output.status.success(), "{output:?}");
    Ok(output)
}

fn cargo_check(repo: &Repo, event: &str, run: &str, selection: &[&str]) -> ResultTest {
    cargo_check_with_setting(repo, event, run, selection, None)
}

fn cargo_check_with_setting(
    repo: &Repo,
    event: &str,
    run: &str,
    selection: &[&str],
    setting: Option<(&str, &str)>,
) -> ResultTest {
    let cargo = toolchain_binary("cargo")?;
    let mut process = command(repo, event, run);
    if let Some((name, value)) = setting {
        process.env(name, value);
    }
    prepare_cargo_check(repo, &mut process, &cargo, selection)?;
    succeed(&mut process)?;
    Ok(())
}

fn prepare_cargo_check(
    repo: &Repo,
    process: &mut Command,
    cargo: &str,
    selection: &[&str],
) -> ResultTest {
    prepare_cargo(repo, process, cargo)?;
    check_args(process, selection);
    Ok(())
}

fn check_args(process: &mut Command, selection: &[&str]) {
    process
        .args([
            "check",
            "--locked",
            "--offline",
            "--message-format=json-render-diagnostics",
        ])
        .args(selection);
}

fn prepare_cargo(repo: &Repo, process: &mut Command, cargo: &str) -> ResultTest {
    for file in ["velnor-run.log", "velnor-invocations.jsonl"] {
        fs::write(repo.root().join("run-temp").join(file), "")?;
    }
    cargo_args(repo, process, cargo);
    Ok(())
}

fn cargo_args(repo: &Repo, process: &mut Command, cargo: &str) {
    process
        .env("CARGO_TARGET_DIR", repo.root().join("target"))
        .args(["run", "--", cargo]);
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
    let json = fs::read_to_string(repo.root().join("run-temp/ci-metrics.json"))?;
    assert!(!json.contains("\"graph_environment\":"));
    let metrics: LaneMetrics = serde_json::from_str(&json)?;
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
    let prefix = format!(".: cannot verify restored-input reuse for {package} v0.1.0: ");
    assert!(
        waste(metrics).iter().any(|line| {
            line.starts_with(&prefix)
                && line.ends_with("; the restore does not show a matching unit")
        }),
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

fn captured(repo: &Repo) -> Result<Invocation, Box<dyn std::error::Error>> {
    let text = fs::read_to_string(repo.root().join("run-temp/velnor-invocations.jsonl"))?;
    Ok(serde_json::from_str(text.trim())?)
}

fn hashes(invocation: &Invocation, package: &str) -> std::collections::BTreeSet<String> {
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
