// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_model::RepoView;
use velnor_rust::TIMINGS_PATH;

use crate::pipeline::{pin_helper, view, workflow};

type TestResult = Result<(), Box<dyn Error>>;

const SELF_HOSTED: &str = "runner = \"ubuntu-26.04-scale-set\"\nhosted = false\n";
const HOSTED: &str = "runner = \"ubuntu-26.04\"\nhosted = true\n";
const TIMED: &str = r#"{"Cargo.toml": {"lint_build_seconds": 60, "test_build_seconds": 90, "test_seconds": 4}}"#;

fn repo(config: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut repo = view(&["Cargo.toml"], Some(config.as_bytes()))?;
    repo.tracked_paths.insert(TIMINGS_PATH);
    repo.files.insert(TIMINGS_PATH, TIMED.as_bytes().to_vec());
    pin_helper(&mut repo, "0.1.129")?;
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

#[test]
fn a_helper_pin_below_the_runner_cost_release_keeps_the_hosted_price_on_a_self_hosted_runner()
-> TestResult {
    let mut old = repo(SELF_HOSTED)?;
    pin_helper(&mut old, "0.1.99")?;
    let text = workflow(&old)?;
    assert_eq!(price(&text), Some(5), "{text}");
    assert!(has_job(&text, "rust-lint"), "{text}");
    assert!(has_job(&text, "rust-test"), "{text}");
    assert!(!has_job(&text, "rust"), "{text}");
    Ok(())
}

#[test]
fn a_parallel_test_lane_keeps_the_plan_job_and_the_reason_says_so() -> TestResult {
    let lane = "\n[[test_lane]]\nroot = \".\"\nall_features = true\njob = \"parallel\"\nrunner = \"ubuntu-26.04\"\nhosted = true\n";
    let text = workflow(&repo(&format!("{SELF_HOSTED}{lane}"))?)?;
    assert_eq!(price(&text), Some(120), "{text}");
    assert!(has_job(&text, "rust-plan"), "{text}");
    assert!(
        text.contains("a parallel test lane, a helper root, gate_on_plan or a private-sources handoff keeps the plan job"),
        "{text}"
    );
    Ok(())
}

#[test]
fn a_zero_second_job_cost_is_refused_by_name() -> TestResult {
    let config = format!("{SELF_HOSTED}\n[runner_cost]\nsecond_job_seconds = 0\n");
    let error = workflow(&repo(&config)?).err().ok_or("a zero cost was accepted")?;
    assert!(error.to_string().contains("runner_cost.second_job_seconds"), "{error}");
    Ok(())
}

#[test]
fn the_single_job_audits_after_its_test_build_like_the_split_does() -> TestResult {
    for shape in ["one-job", "lint-test"] {
        let text = workflow(&repo(&format!("{SELF_HOSTED}shape = \"{shape}\"\n"))?)?;
        assert!(text.contains("inputs audit --root ."), "{shape}: {text}");
        assert!(!text.contains("Build every target"), "{shape}: {text}");
    }
    Ok(())
}
