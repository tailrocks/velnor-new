// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::fold_lints::{is_folded, jobs_of, steps, with_policy};
use crate::lint_lane::LINT;
use crate::pipeline::workflow;
use crate::private_sources::SECTION;

const BASE_TIMEOUT: u64 = 30;

#[test]
fn the_rust_job_timeout_covers_the_budget_of_every_folded_step() -> TestResult {
    let text = workflow(&with_policy(LINT)?)?;
    let jobs = jobs_of(&text)?;
    let rust = &jobs["rust"];
    let budget: u64 = steps(rust)
        .iter()
        .filter(|step| is_folded(step))
        .filter_map(|step| step["timeout-minutes"].as_u64())
        .sum();
    assert!(budget > 0, "{text}");
    assert_eq!(rust["timeout-minutes"], BASE_TIMEOUT + budget, "{text}");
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
