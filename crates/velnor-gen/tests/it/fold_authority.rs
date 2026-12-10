// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::fold_lints::{is_folded, jobs_of, steps, with_policy};
use crate::lint_lane::LINT;
use crate::pipeline::workflow;
use crate::private_sources::SECTION;

const TIMEOUT: &str = "timeout_minutes = 41\n";
const SEPARATE: [&str; 5] = [
    "rust",
    "policy",
    "lint-jactionlint",
    "lint-alint",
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
    assert!(rust["env"].is_null(), "{rust}");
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
