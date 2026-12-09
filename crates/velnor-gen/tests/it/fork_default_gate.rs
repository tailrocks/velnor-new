// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_files;
use velnor_model::{RepoView, RunnerArch, RunnerLabel};
use velnor_rust::{LOCK_PATH, detect};

use crate::base_save::pinned;
use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view};
use crate::release_fixture::{LOCK, release_view};

const PINS: [&str; 4] = ["0.1.81", "0.1.124", "0.1.125", "0.1.200"];

fn config_of(pin: &str, config: &str) -> Result<velnor_model::RustCiConfig, Box<dyn std::error::Error>> {
    let mut repo: RepoView = view(&["Cargo.toml"], Some(config.as_bytes()))?;
    pin_helper(&mut repo, pin)?;
    Ok(detect(&repo)?.config)
}

#[test]
fn the_fork_fallback_follows_the_platform_at_every_pin() -> TestResult {
    for pin in PINS {
        let rows = [
            ("runner = 'ubuntu-26.04-scale-set'\n", RunnerLabel::fallback(RunnerArch::X64)),
            ("runner = 'linux-arm64-pool'\n", RunnerLabel::fallback(RunnerArch::Arm64)),
            ("runner = 'macos-15-pool'\n", RunnerLabel::from_static("macos-15")),
        ];
        for (config, wanted) in rows {
            let config = config_of(pin, config)?;
            assert_eq!(config.fork_runner, wanted, "{pin}: {config:?}");
        }
    }
    Ok(())
}

#[test]
fn an_explicit_fork_runner_is_kept_at_every_pin() -> TestResult {
    for pin in PINS {
        let config = config_of(pin, "runner = 'ubuntu-26.04-scale-set'\nfork_runner = 'ubuntu-26.04'\n")?;
        assert_eq!(config.fork_runner.as_str(), "ubuntu-26.04", "{pin}");
    }
    Ok(())
}

#[test]
fn the_default_runner_family_is_the_pinned_hosted_label_at_every_pin() -> TestResult {
    for pin in PINS {
        let config = config_of(pin, "")?;
        let hosted = RunnerLabel::fallback(RunnerArch::X64);
        assert_eq!(config.runner, hosted, "{pin} runner");
        assert_eq!(config.fork_runner, hosted, "{pin} fork_runner");
        assert!(config.hosted_runners.contains(&hosted), "{pin} hosted_runners");
        let model = velnor_model::RustCiConfig::default();
        assert_eq!(model.runner, hosted, "{pin} default_for runner");
        assert_eq!(model.fork_runner, hosted, "{pin} default_for fork_runner");
        assert!(model.hosted_runners.contains(&hosted), "{pin} default_for hosted_runners");
    }
    Ok(())
}

#[test]
fn the_cleanup_job_default_is_the_pinned_hosted_label() -> TestResult {
    for pin in ["0.1.102", "0.1.124", "0.1.125", "0.1.200"] {
        let text = expected_files(&pinned(pin, "")?)?
            .remove(&velnor_render::DELTA_CLEANUP_PATH)
            .ok_or("no cleanup workflow")?;
        let wanted = velnor_model::RUNNER_X64;
        assert!(
            text.contains(&format!("    runs-on: {wanted}\n")),
            "{pin}: {text}"
        );
    }
    Ok(())
}

#[test]
fn a_declared_workflow_without_a_runner_runs_on_the_pinned_hosted_label() -> TestResult {
    let config = "[[workflow]]\nfile = \"checks\"\nname = \"CI\"\n\n[workflow.on.workflow_dispatch]\n\n[[workflow.job]]\nid = \"check\"\n\n[[workflow.job.step]]\nname = \"Check\"\nrun = \"echo ok\"\n";
    for pin in PINS {
        let mut repo = release_view(&[], None)?;
        repo.files.insert(LOCK_PATH, LOCK.replace("0.1.81", pin).into_bytes());
        repo.files.insert(
            velnor_model::RepoPath::new(".velnor/workflows.toml")?,
            config.as_bytes().to_vec(),
        );
        let text = expected_files(&repo)?
            .remove(&velnor_model::RepoPath::new(".github/workflows/checks.yml")?)
            .ok_or("no checks.yml")?;
        let wanted = velnor_model::RUNNER_X64;
        assert!(text.contains(&format!("    runs-on: {wanted}\n")), "{pin}: {text}");
    }
    Ok(())
}
