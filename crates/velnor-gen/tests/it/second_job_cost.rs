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

fn job<'a>(text: &'a str, id: &str) -> Option<&'a str> {
    let start = text.find(&format!("\n  {id}:\n"))? + 1;
    let rest = &text[start..];
    let end = rest[1..]
        .match_indices("\n  ")
        .find(|(at, _)| {
            let line = &rest[at + 2..];
            !line.starts_with(' ') && !line.starts_with('#')
        })
        .map_or(rest.len(), |(at, _)| at + 1);
    Some(&rest[..end])
}

#[test]
fn a_self_hosted_runner_prices_a_second_job_at_120_seconds_and_keeps_one_job() -> TestResult {
    let text = workflow(&repo(SELF_HOSTED)?)?;
    assert!(job(&text, "rust").is_some(), "{text}");
    assert!(job(&text, "rust-plan").is_none(), "{text}");
    assert!(job(&text, "rust-lint").is_none(), "{text}");
    assert!(text.contains("120 s a second job adds"), "{text}");
    Ok(())
}

#[test]
fn the_runner_cost_key_sets_the_price_of_a_second_job_on_a_self_hosted_runner() -> TestResult {
    let config = format!("{SELF_HOSTED}\n[runner_cost]\nsecond_job_seconds = 30\n");
    let text = workflow(&repo(&config)?)?;
    assert!(job(&text, "rust-lint").is_some(), "{text}");
    assert!(text.contains("30 s a second job adds"), "{text}");
    let hosted = format!("{HOSTED}\n[runner_cost]\nsecond_job_seconds = 500\n");
    let text = workflow(&repo(&hosted)?)?;
    assert!(job(&text, "rust-lint").is_some(), "{text}");
    assert!(text.contains("5 s a second job adds"), "{text}");
    Ok(())
}

#[test]
fn an_explicit_lint_test_shape_on_a_self_hosted_runner_has_no_plan_job() -> TestResult {
    let text = workflow(&repo(&format!("{SELF_HOSTED}shape = \"lint-test\"\n"))?)?;
    assert!(job(&text, "rust-plan").is_none(), "{text}");
    for id in ["rust-lint", "rust-test"] {
        let body = job(&text, id).ok_or(format!("{id} is missing: {text}"))?;
        assert!(body.contains("- id: plan\n"), "{id} does not plan: {body}");
        assert!(!body.contains("rust-plan"), "{id} reads rust-plan: {body}");
    }
    let required = job(&text, "required").ok_or("no required job")?;
    assert!(!required.contains("rust-plan"), "{required}");
    let hosted = workflow(&repo(&format!("{HOSTED}shape = \"lint-test\"\n"))?)?;
    assert!(job(&hosted, "rust-plan").is_some(), "{hosted}");
    Ok(())
}
