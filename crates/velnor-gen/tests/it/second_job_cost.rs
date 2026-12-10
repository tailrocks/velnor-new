// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_model::RepoView;
use velnor_rust::TIMINGS_PATH;

use crate::pipeline::{view, workflow};

type TestResult = Result<(), Box<dyn Error>>;

const SELF_HOSTED: &str = "runner = \"ubuntu-26.04-scale-set\"\nhosted = false\n";
const HOSTED: &str = "runner = \"ubuntu-26.04\"\nhosted = true\n";
const TIMED: &str = r#"{"Cargo.toml": {"lint_build_seconds": 60, "test_build_seconds": 90, "test_seconds": 4}}"#;

fn repo(config: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut repo = view(&["Cargo.toml"], Some(config.as_bytes()))?;
    repo.tracked_paths.insert(TIMINGS_PATH);
    repo.files.insert(TIMINGS_PATH, TIMED.as_bytes().to_vec());
    Ok(repo)
}

fn has_job(text: &str, id: &str) -> bool {
    text.contains(&format!("\n  {id}:\n"))
}

fn price(text: &str) -> Option<u64> {
    let before = text.split(" s a second job adds").next()?;
    before.rsplit(' ').next()?.parse().ok()
}

#[test]
fn a_self_hosted_runner_prices_a_second_job_at_120_seconds_and_keeps_one_job() -> TestResult {
    let text = workflow(&repo(SELF_HOSTED)?)?;
    assert_eq!(price(&text), Some(120), "{text}");
    assert!(has_job(&text, "rust"), "{text}");
    assert!(!has_job(&text, "rust-plan"), "{text}");
    assert!(!has_job(&text, "rust-lint"), "{text}");
    Ok(())
}

#[test]
fn the_runner_cost_key_sets_the_price_of_a_second_job_on_a_self_hosted_runner() -> TestResult {
    let config = format!("{SELF_HOSTED}\n[runner_cost]\nsecond_job_seconds = 30\n");
    let text = workflow(&repo(&config)?)?;
    assert_eq!(price(&text), Some(30), "{text}");
    assert!(has_job(&text, "rust-lint"), "{text}");
    let hosted = format!("{HOSTED}\n[runner_cost]\nsecond_job_seconds = 500\n");
    let text = workflow(&repo(&hosted)?)?;
    assert_eq!(price(&text), Some(5), "{text}");
    assert!(has_job(&text, "rust-lint"), "{text}");
    Ok(())
}

#[test]
fn an_explicit_lint_test_shape_on_a_self_hosted_runner_still_splits_and_says_why() -> TestResult {
    let text = workflow(&repo(&format!("{SELF_HOSTED}shape = \"lint-test\"\n"))?)?;
    assert!(has_job(&text, "rust-lint"), "{text}");
    assert!(has_job(&text, "rust-test"), "{text}");
    assert!(text.contains("shape = \"lint-test\" in .velnor/rust-ci.toml"), "{text}");
    Ok(())
}
