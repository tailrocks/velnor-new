// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::expected_with_notes;
use velnor_model::RepoPath;

use crate::facts::TestResult;
use crate::fold_lints::{is_folded, jobs_of, steps, with_policy};
use crate::golden::{load, sample_dirs, samples};
use crate::lint_lane::LINT;
use crate::pipeline::workflow;
use crate::private_sources::SECTION;
use crate::private_sources_handoff::HANDOFF_SECTION;

const TIMEOUT: &str = "timeout_minutes = 41\n";
const SEPARATE: [&str; 4] = [
    "rust",
    "policy",
    "lint-jactionlint",
    "lint-lint-generator-samples",
];

fn budget(jobs: &serde_json::Value, id: &str) -> Result<u64, Box<dyn std::error::Error>> {
    jobs[id]["timeout-minutes"]
        .as_u64()
        .ok_or_else(|| format!("{id} has no timeout-minutes in {jobs}").into())
}

#[test]
fn the_rust_job_timeout_is_the_sum_of_the_budgets_of_the_jobs_the_fold_removed() -> TestResult {
    let folded = jobs_of(&workflow(&with_policy(&format!("{TIMEOUT}{LINT}"))?)?)?;
    let separate = jobs_of(&workflow(&with_policy(&format!(
        "{TIMEOUT}{SECTION}{LINT}"
    ))?)?)?;
    let mut expected = 0;
    for id in SEPARATE {
        expected += budget(&separate, id)?;
    }
    assert!(expected > 41, "{separate}");
    assert_eq!(budget(&folded, "rust")?, expected, "{folded}");
    Ok(())
}

#[test]
fn the_rust_job_that_runs_the_folded_steps_holds_no_secret_and_no_job_environment() -> TestResult {
    let text = workflow(&with_policy(LINT)?)?;
    let jobs = jobs_of(&text)?;
    let rust = &jobs["rust"];
    assert!(steps(rust).iter().any(is_folded), "{text}");
    assert!(!rust.to_string().contains("secrets."), "{rust}");
    // The v30 runtime environment (mbx shim/scheduler and Bun/Oxc caps) is
    // the only job-level env the folded job may hold; folded lints bring their
    // own step env and must not contribute any.
    let allowed = [
        "MBX_CARGO_SHIM_MODE",
        "MBX_SCHEDULER",
        "MBX_SCHEDULER_PRESSURE",
        "MBX_LINKER",
        "MBX_REMOTE_MODE",
        "TSRS_FAST",
        "OXLINT_THREADS",
        "RAYON_NUM_THREADS",
    ];
    if let Some(env) = rust["env"].as_object() {
        for key in env.keys() {
            assert!(allowed.contains(&key.as_str()), "unexpected job env {key}: {rust}");
        }
    }
    Ok(())
}

#[test]
fn a_rust_job_that_holds_the_private_sources_app_key_keeps_policy_and_lints_as_jobs() -> TestResult
{
    let text = workflow(&with_policy(&format!("{SECTION}{LINT}"))?)?;
    let jobs = jobs_of(&text)?;
    let rust = &jobs["rust"];
    assert!(
        steps(rust).iter().any(|step| step["id"] == "private-token"),
        "{text}"
    );
    assert!(!steps(rust).iter().any(is_folded), "{text}");
    assert!(jobs["policy"].is_object(), "{text}");
    assert!(jobs["lint-jactionlint"].is_object(), "{text}");
    Ok(())
}

#[test]
fn a_secret_patterns_lint_keeps_its_own_job() -> TestResult {
    let config = format!("{LINT}[[lint]]\nkind = 'secret-patterns'\n");
    let text = workflow(&with_policy(&config)?)?;
    let jobs = jobs_of(&text)?;
    assert!(jobs["lint-secret-patterns"].is_object(), "{text}");
    assert!(
        !steps(&jobs["rust"]).iter().any(|step| {
            step["run"]
                .as_str()
                .is_some_and(|run| run.contains("scan-secrets"))
        }),
        "{text}"
    );
    assert!(steps(&jobs["rust"]).iter().any(is_folded), "{text}");
    Ok(())
}

fn secret_in_folded_job_env(jobs: &serde_json::Value) -> Option<String> {
    let rust = &jobs["rust"];
    if !steps(rust).iter().any(is_folded) {
        return None;
    }
    let env = rust["env"].to_string();
    (env.contains("secrets.") || env.contains("${{ github.token")).then_some(env)
}

#[test]
fn a_secret_in_the_job_env_of_a_rust_job_with_a_folded_step_is_flagged() {
    let folded = serde_json::json!({"name": "Dependency policy"});
    let plain = serde_json::json!({"name": "Check out"});
    for env in [
        serde_json::json!({"X": "${{ secrets.X }}"}),
        serde_json::json!({"X": "${{ github.token }}"}),
    ] {
        let jobs = serde_json::json!({"rust": {"env": env, "steps": [plain, folded]}});
        assert!(secret_in_folded_job_env(&jobs).is_some(), "{jobs}");
    }
    let constant =
        serde_json::json!({"rust": {"env": {"VELNOR_MBX_REPORTS": "true"}, "steps": [folded]}});
    assert!(secret_in_folded_job_env(&constant).is_none());
    let unfolded =
        serde_json::json!({"rust": {"env": {"X": "${{ secrets.X }}"}, "steps": [plain]}});
    assert!(secret_in_folded_job_env(&unfolded).is_none());
}

#[test]
fn no_sample_rust_job_that_holds_a_folded_step_has_a_secret_in_its_job_env() -> TestResult {
    let mut folded_jobs = 0;
    for sample in sample_dirs(&samples())? {
        let (files, _) = expected_with_notes(&load(&sample)?)?;
        for (path, text) in files {
            if !path.as_str().starts_with(".github/workflows/") {
                continue;
            }
            let jobs = jobs_of(&text)?;
            if steps(&jobs["rust"]).iter().any(is_folded) {
                folded_jobs += 1;
            }
            assert_eq!(secret_in_folded_job_env(&jobs), None, "{}", path.as_str());
        }
    }
    assert!(folded_jobs >= 4, "{folded_jobs} folded rust jobs");
    Ok(())
}

#[test]
fn a_workflow_with_the_sealed_hand_off_keeps_policy_and_lints_as_jobs() -> TestResult {
    let mut repo = with_policy(&format!("{HANDOFF_SECTION}{LINT}"))?;
    let mise = RepoPath::new("mise.toml")?;
    let pinned = String::from_utf8(repo.files[&mise].clone())?
        .replace("jactionlint = ", "node = \"24.11.0\"\njactionlint = ");
    repo.files.insert(mise, pinned.into_bytes());
    let text = workflow(&repo)?;
    let jobs = jobs_of(&text)?;
    assert!(!steps(&jobs["rust"]).iter().any(is_folded), "{text}");
    assert!(jobs["policy"].is_object(), "{text}");
    assert!(jobs["lint-jactionlint"].is_object(), "{text}");
    Ok(())
}

#[test]
fn a_fold_that_would_pass_the_job_limit_keeps_policy_and_lints_as_jobs() -> TestResult {
    let text = workflow(&with_policy(&format!("timeout_minutes = 356\n{LINT}"))?)?;
    let jobs = jobs_of(&text)?;
    assert!(!steps(&jobs["rust"]).iter().any(is_folded), "{text}");
    assert_eq!(jobs["rust"]["timeout-minutes"], 356, "{text}");
    assert!(jobs["policy"].is_object(), "{text}");
    for id in [
        "lint-jactionlint",
        "lint-alint",
        "lint-lint-generator-samples",
    ] {
        assert!(jobs[id].is_object(), "{id} missing in {text}");
    }
    Ok(())
}
