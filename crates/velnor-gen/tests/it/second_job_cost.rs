// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_gen::GenerateError;
use velnor_model::RepoView;
use velnor_rust::TIMINGS_PATH;

use crate::pipeline::{pin_helper, view, workflow};

type TestResult = Result<(), Box<dyn Error>>;

const SELF_HOSTED: &str = "runner = \"ubuntu-26.04-scale-set\"\nhosted = false\n";
const HOSTED: &str = "runner = \"ubuntu-26.04\"\nhosted = true\n";
const TIMED: &str =
    r#"{"Cargo.toml": {"lint_build_seconds": 60, "test_build_seconds": 90, "test_seconds": 4}}"#;
const FAST_TIMED: &str =
    r#"{"Cargo.toml": {"lint_build_seconds": 4, "test_build_seconds": 9, "test_seconds": 4}}"#;

fn repo(config: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut repo = view(&["Cargo.toml"], Some(config.as_bytes()))?;
    repo.tracked_paths.insert(TIMINGS_PATH);
    repo.files.insert(TIMINGS_PATH, TIMED.as_bytes().to_vec());
    pin_helper(&mut repo, "0.1.134")?;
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
    assert!(
        text.contains("shape = \"lint-test\" in .velnor/rust-ci.toml"),
        "{text}"
    );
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
    let error = workflow(&repo(&config)?)
        .err()
        .ok_or("a zero cost was accepted")?;
    assert!(
        error.to_string().contains("runner_cost.second_job_seconds"),
        "{error}"
    );
    Ok(())
}

#[test]
fn runner_cost_is_refused_under_a_helper_pin_below_the_release_that_reads_it() -> TestResult {
    let config = format!("{SELF_HOSTED}\n[runner_cost]\nsecond_job_seconds = 30\n");
    let mut old = repo(&config)?;
    pin_helper(&mut old, "0.1.133")?;
    let error = workflow(&old)
        .err()
        .ok_or("a 0.1.133 pin rendered the runner cost")?;
    assert!(
        matches!(
            error.downcast_ref::<GenerateError>(),
            Some(GenerateError::ConfigKeyHelperTooOld {
                key: "runner_cost",
                first: (0, 1, 134),
                ..
            })
        ),
        "{error:?}"
    );
    Ok(())
}

#[test]
fn a_pin_below_the_runner_cost_release_keeps_the_one_job_reason_it_had() -> TestResult {
    let mut old = repo(SELF_HOSTED)?;
    pin_helper(&mut old, "0.1.133")?;
    old.files
        .insert(TIMINGS_PATH, FAST_TIMED.as_bytes().to_vec());
    let text = workflow(&old)?;
    assert!(
        text.contains(
            "one job: the shorter build takes 4 s, not longer than the 5 s a second job adds"
        ),
        "{text}"
    );
    Ok(())
}

fn job_text(text: &str, id: &str) -> String {
    let mut depth = None;
    let mut out = String::new();
    for line in text.lines() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        match depth {
            None if trimmed == format!("{id}:") => depth = Some(indent),
            Some(at) if !trimmed.is_empty() && indent == at && !trimmed.starts_with('#') => break,
            _ => {}
        }
        if depth.is_some() {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

fn block_lines<'a>(section: &'a str, key: &str) -> Vec<&'a str> {
    let mut block = Vec::new();
    let mut depth = None;
    for line in section.lines() {
        let trimmed = line.trim_start();
        let indent = line.len() - trimmed.len();
        match depth {
            None if trimmed == format!("{key}:") => depth = Some(indent),
            Some(at) if !trimmed.is_empty() && indent <= at => break,
            Some(_) if !trimmed.is_empty() => block.push(trimmed),
            _ => {}
        }
    }
    block
}

#[test]
fn a_fork_pull_request_stays_on_the_fork_runner_in_the_single_job() -> TestResult {
    let text = workflow(&repo(SELF_HOSTED)?)?;
    let rust = job_text(&text, "rust");
    assert!(
        rust.contains(
            "(!startsWith(github.event_name, ''pull_request'') || github.event.pull_request.head.repo.full_name == github.repository) && (github.event_name != ''merge_group'' || (startsWith(github.ref, ''refs/heads/gh-readonly-queue/'') && github.ref == github.event.merge_group.head_ref && github.sha == github.event.merge_group.head_sha)) && ''ubuntu-26.04-scale-set'' || ''ubuntu-26.04'' }}'"
        ),
        "{text}"
    );
    Ok(())
}

fn permissions_of(text: &str, id: &str) -> Vec<String> {
    let mut scopes: Vec<String> = block_lines(&job_text(text, id), "permissions")
        .into_iter()
        .map(str::to_owned)
        .collect();
    scopes.sort_unstable();
    scopes
}

#[test]
fn the_single_job_holds_contents_read_and_no_scope_a_step_does_not_use() -> TestResult {
    let text = workflow(&repo(SELF_HOSTED)?)?;
    assert_eq!(permissions_of(&text, "rust"), ["contents: read"], "{text}");
    assert!(
        job_text(&text, "rust").contains("cache-mode: write"),
        "{text}"
    );
    Ok(())
}

#[test]
fn the_merge_group_ask_runs_in_a_job_of_its_own_so_the_single_job_keeps_contents_read() -> TestResult
{
    let config = format!("{SELF_HOSTED}\n[ci]\nskip_push_after_merge_group = true\n");
    let text = workflow(&repo(&config)?)?;
    assert_eq!(permissions_of(&text, "rust"), ["contents: read"], "{text}");
    assert!(
        !job_text(&text, "rust").contains("merge-group-passed"),
        "{text}"
    );
    assert_eq!(
        permissions_of(&text, "rust-merge-group"),
        ["actions: read", "contents: read"],
        "{text}"
    );
    assert!(
        job_text(&text, "rust-merge-group").contains("merge-group-passed"),
        "{text}"
    );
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
