// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::looks_github_hosted;

use crate::facts::TestResult;
use crate::pipeline::{view, workflow};
use crate::trusted_events::{Event, REPOSITORY, events, runs_on};

const SCALE_SET: &str = "ubuntu-26.04-scale-set";

fn fenced(scale_set: &str, fork: &str) -> String {
    format!(
        "${{{{ !startsWith(github.event_name, 'pull_request') && '{scale_set}' || '{fork}' }}}}"
    )
}

fn jobs(
    config: &str,
) -> Result<serde_json::Map<String, serde_json::Value>, Box<dyn std::error::Error>> {
    let repo = view(&["Cargo.toml", "tools/Cargo.toml"], Some(config.as_bytes()))?;
    let yaml: serde_json::Value = crate::yaml_tree::document(&workflow(&repo)?)?;
    Ok(yaml["jobs"].as_object().ok_or("jobs missing")?.clone())
}

#[test]
fn every_self_hosted_job_runs_on_a_hosted_runner_for_every_pull_request() -> TestResult {
    for shape in [
        "",
        "shape = 'one-job'\n",
        "shape = 'lint-test'\n",
        "shape = 'groups'\n",
    ] {
        let jobs = jobs(&format!("runner = '{SCALE_SET}'\n{shape}"))?;
        assert!(jobs.len() > 1, "{shape}: {jobs:?}");
        for (id, job) in &jobs {
            assert_eq!(
                job["runs-on"].as_str(),
                Some(fenced(SCALE_SET, "ubuntu-latest").as_str()),
                "{shape}: {id}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_runner_declared_hosted_needs_no_fence() -> TestResult {
    for runner in ["ubuntu-latest", "ubuntu-24.04"] {
        let jobs = jobs(&format!("runner = '{runner}'\nhosted = true\n"))?;
        for (id, job) in &jobs {
            assert_eq!(job["runs-on"].as_str(), Some(runner), "{id}");
        }
    }
    Ok(())
}

#[test]
fn the_fork_runner_is_configurable_and_must_be_hosted_and_match_the_lock_platform() -> TestResult {
    let jobs = jobs(&format!(
        "runner = '{SCALE_SET}'\nfork_runner = 'ubuntu-24.04'\n"
    ))?;
    for (id, job) in &jobs {
        assert_eq!(
            job["runs-on"].as_str(),
            Some(fenced(SCALE_SET, "ubuntu-24.04").as_str()),
            "{id}"
        );
    }
    for fork_runner in [SCALE_SET, "macos-15", "ubuntu-24.04-arm", "x'y"] {
        let repo = view(
            &["Cargo.toml"],
            Some(format!("runner = '{SCALE_SET}'\nfork_runner = \"{fork_runner}\"\n").as_bytes()),
        )?;
        let error = workflow(&repo)
            .err()
            .ok_or_else(|| format!("fork_runner {fork_runner} accepted"))?
            .to_string();
        assert!(error.contains("fork_runner"), "{error}");
    }
    Ok(())
}

#[test]
fn unknown_primary_platform_accepts_only_a_linux_x64_fork_runner() -> TestResult {
    let default = jobs("runner = 'velnor-box'\n")?;
    for (id, job) in &default {
        assert_eq!(
            job["runs-on"].as_str(),
            Some(fenced("velnor-box", "ubuntu-latest").as_str()),
            "{id}"
        );
    }
    let explicit = jobs("runner = 'velnor-box'\nfork_runner = 'ubuntu-24.04'\n")?;
    assert!(explicit.values().all(|job| {
        job["runs-on"].as_str() == Some(fenced("velnor-box", "ubuntu-24.04").as_str())
    }));
    for fork_runner in ["windows-latest", "macos-15", "ubuntu-24.04-arm"] {
        let repo = view(
            &["Cargo.toml"],
            Some(format!("runner = 'velnor-box'\nfork_runner = \"{fork_runner}\"\n").as_bytes()),
        )?;
        let error = workflow(&repo)
            .err()
            .ok_or_else(|| format!("fork_runner {fork_runner} accepted"))?
            .to_string();
        assert!(error.contains("fork_runner"), "{error}");
    }
    Ok(())
}

fn runs_on_each_event(config: &str, expected: impl Fn(&Event) -> &'static str) -> TestResult {
    let jobs = jobs(config)?;
    assert!(jobs.len() > 1, "{jobs:?}");
    for (id, job) in &jobs {
        let expression = job["runs-on"].as_str().ok_or("runs-on missing")?;
        for (event, _) in events() {
            assert_eq!(
                runs_on(expression, &event, &[])?,
                expected(&event),
                "{id}: {} {:?}: {expression}",
                event.name,
                event.head_repository
            );
        }
    }
    Ok(())
}

fn pull_request(event: &Event) -> bool {
    event.name.starts_with("pull_request")
}

#[test]
fn a_self_hosted_runner_never_runs_a_pull_request_unless_pr_runner_says_so() -> TestResult {
    runs_on_each_event(&format!("runner = '{SCALE_SET}'\n"), |event| {
        if pull_request(event) {
            "ubuntu-latest"
        } else {
            SCALE_SET
        }
    })
}

#[test]
fn pr_runner_equal_to_the_runner_admits_only_same_repository_pull_requests() -> TestResult {
    runs_on_each_event(
        &format!("runner = '{SCALE_SET}'\npr_runner = '{SCALE_SET}'\n"),
        |event| {
            if pull_request(event) && event.head_repository != Some(REPOSITORY) {
                "ubuntu-latest"
            } else {
                SCALE_SET
            }
        },
    )
}

#[test]
fn a_separate_pr_runner_takes_same_repository_pull_requests_and_nothing_else() -> TestResult {
    let pool = "ubuntu-26.04-scale-set-pr";
    runs_on_each_event(
        &format!("runner = '{SCALE_SET}'\npr_runner = '{pool}'\n"),
        |event| match (pull_request(event), event.head_repository) {
            (false, _) => SCALE_SET,
            (true, Some(head)) if head == REPOSITORY => pool,
            (true, _) => "ubuntu-latest",
        },
    )
}

#[test]
fn pr_runner_must_be_the_runner_or_share_its_platform_and_never_be_the_trusted_pool() -> TestResult
{
    for (config, why) in [
        ("pr_runner = 'macos-15'\n", "another platform"),
        ("pr_runner = 'x'\n", "an unknown label"),
        (
            "pr_runner = 'a b'\n",
            "a label that is not safe in an expression",
        ),
        (
            "trusted_runner = 'velnor-trusted'\npr_runner = 'velnor-trusted'\n",
            "the trusted pool",
        ),
    ] {
        let repo = view(
            &["Cargo.toml"],
            Some(format!("runner = '{SCALE_SET}'\n{config}").as_bytes()),
        )?;
        let error = workflow(&repo)
            .err()
            .ok_or_else(|| format!("{why} accepted"))?
            .to_string();
        assert!(error.contains("pr_runner"), "{why}: {error}");
    }
    Ok(())
}

#[test]
fn looks_github_hosted_accepts_every_listed_label() {
    for label in [
        "ubuntu-latest",
        "ubuntu-24.04",
        "ubuntu-22.04",
        "ubuntu-24.04-arm",
        "ubuntu-22.04-arm",
        "ubuntu-26.04",
        "ubuntu-26.04-arm",
        "ubuntu-slim",
        "macos-latest",
        "macos-latest-large",
        "macos-26",
        "macos-26-xlarge",
        "macos-26-intel",
        "macos-26-large",
        "macos-15",
        "macos-15-large",
        "macos-15-xlarge",
        "macos-15-intel",
        "macos-14",
        "windows-latest",
        "windows-2025",
        "windows-2025-vs2026",
        "windows-2022",
        "windows-11-arm",
        "windows-11-vs2026-arm",
        "Ubuntu-Latest",
    ] {
        assert!(looks_github_hosted(label), "{label}");
    }
}

#[test]
fn looks_github_hosted_rejects_every_look_alike_label() {
    for label in [
        "ubuntu-",
        "ubuntu-999.99",
        "ubuntu-24.04-armx",
        "ubuntu-26.04-scale-set",
        "windows-2019",
        "macos-13",
        "velnor-box",
        "",
    ] {
        assert!(!looks_github_hosted(label), "{label}");
    }
}

#[test]
fn the_docs_do_not_claim_the_fence_is_a_security_boundary() {
    let docs = include_str!("../../../../generator/CONFIG.md");
    assert!(!docs.contains("must never run on a self-hosted runner"));
    assert!(docs.contains("Require approval for all outside collaborators"));
    assert!(docs.contains("runner group"));
}

#[test]
fn a_fork_fenced_workflow_never_listens_for_privileged_triggers() -> TestResult {
    for shape in [
        "",
        "shape = 'one-job'\n",
        "shape = 'lint-test'\n",
        "shape = 'groups'\n",
    ] {
        for (runner, hosted) in [(SCALE_SET, ""), ("ubuntu-latest", "hosted = true\n")] {
            let repo = view(
                &["Cargo.toml", "tools/Cargo.toml"],
                Some(format!("runner = '{runner}'\n{hosted}{shape}").as_bytes()),
            )?;
            let yaml: serde_json::Value = crate::yaml_tree::document(&workflow(&repo)?)?;
            let triggers = yaml["on"].as_object().ok_or("on missing")?;
            assert!(
                triggers.contains_key("pull_request"),
                "{shape}: {triggers:?}"
            );
            for trigger in ["pull_request_target", "workflow_run"] {
                assert!(
                    !triggers.contains_key(trigger),
                    "{shape}: {runner}: {trigger}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn the_gate_fails_closed_for_forks() -> TestResult {
    for shape in ["", "shape = 'groups'\n"] {
        let jobs = jobs(&format!("runner = '{SCALE_SET}'\n{shape}"))?;
        let gate = jobs.get("required").ok_or("gate missing")?;
        assert_eq!(
            gate["runs-on"].as_str(),
            Some(fenced(SCALE_SET, "ubuntu-latest").as_str()),
            "{shape}"
        );
        assert!(
            gate["if"]
                .as_str()
                .is_some_and(|condition| condition.ends_with("&& (always()) }}")),
            "{gate}"
        );
        assert!(
            gate["needs"]
                .as_array()
                .is_some_and(|needs| !needs.is_empty())
        );
        for (id, job) in &jobs {
            let condition = job["if"].as_str().unwrap_or_default();
            assert!(
                !condition.contains("head.repo") && !condition.contains("fork"),
                "{shape}: {id} skips fork pull requests instead of running them on a hosted runner: {condition}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_self_hosted_label_that_could_break_out_of_the_runs_on_expression_is_refused() -> TestResult {
    for runner in [
        "${{ secrets.TOKEN }}",
        "x' || secrets.TOKEN || 'y",
        "a b",
        "a}}",
    ] {
        let repo = view(
            &["Cargo.toml"],
            Some(format!("runner = \"{runner}\"\n").as_bytes()),
        )?;
        let error = workflow(&repo)
            .err()
            .ok_or_else(|| format!("runner {runner} accepted"))?
            .to_string();
        assert!(error.contains("runner"), "{error}");
    }
    Ok(())
}

#[test]
fn only_exact_github_labels_look_github_hosted() {
    for runner in [
        "ubuntu-24.04-arm",
        "windows-11-arm",
        "ubuntu-latest",
        "macos-15",
    ] {
        assert!(velnor_model::looks_github_hosted(runner), "{runner}");
    }
    for runner in [
        "ubuntu-26.04-arm-scale-set",
        "ubuntu-24.04-armada",
        "ubuntu-26.04-scale-set",
        "ubuntu-24.04-arm-",
    ] {
        assert!(!velnor_model::looks_github_hosted(runner), "{runner}");
    }
}
