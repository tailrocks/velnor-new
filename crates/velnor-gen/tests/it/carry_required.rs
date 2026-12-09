// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use serde_json::{Value as Json, json};
use velnor_model::CARRY_VERDICT_STEP;
use velnor_test_support::gh_expr::{Value, evaluate};

use crate::facts::TestResult;
use crate::pr_ci::{DRAFT_REASON, DRAFT_STEP, LABEL_CONFIG, render};
mod base_change;
mod below_gate;
mod provenance;
use crate::pr_ci_sim::{
    Event, context, edited, fork_pull, labeled, other, outcome, pull, strings,
};

const BELOW: &str = "0.1.124";
const AT: &str = "0.1.128";
const HEAD: &str = "8ccf66903c461cebc87cc16ebff86a5b94c48c73";
const MERGE: &str = "2222222222222222222222222222222222222222";
const RUNNERS_CONFIG: &str = "pr_ci = \"label\"\nshape = \"lint-test\"\nrunner = \"ubuntu-26.04-scale-set\"\nfork_runner = \"ubuntu-26.04\"\n";
const ALWAYS_CONFIG: &str = "shape = \"lint-test\"\n";

fn workflow(version: &str, config: &str) -> Result<Json, Box<dyn Error>> {
    Ok(crate::yaml_tree::document(&render(version, config)?)?)
}

fn install_steps() -> [String; 3] {
    [
        "Resolve released helper tools".to_owned(),
        format!("Install velnor-ci {AT}"),
        "Install the released helper launcher".to_owned(),
    ]
}

fn carry_only() -> Vec<String> {
    let mut steps = install_steps().to_vec();
    steps.push(CARRY_VERDICT_STEP.to_owned());
    steps
}

fn forked(mut event: Event) -> Event {
    if let Some(pull) = event.pull_request.as_mut() {
        pull.same_repository = false;
    }
    event
}

fn drafted(mut event: Event) -> Event {
    if let Some(pull) = event.pull_request.as_mut() {
        pull.draft = true;
    }
    event
}

fn value_of(expression: &str, event: &Event) -> Result<Value, Box<dyn Error>> {
    let results = BTreeMap::new();
    let base = context(event, &results, &[]);
    let resolve = |path: &str| match path {
        "github.token" => Ok(Value::Str("fixture-token".to_owned())),
        "github.sha" => Ok(Value::Str(MERGE.to_owned())),
        "github.event.pull_request.head.sha" => Ok(Value::Str(HEAD.to_owned())),
        other => base(other),
    };
    Ok(evaluate(expression, &resolve)?)
}

fn expand(template: &str, event: &Event) -> Result<String, Box<dyn Error>> {
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("${{") {
        out.push_str(&rest[..start]);
        let end = rest.find("}}").ok_or("unterminated expression")?;
        out.push_str(&value_of(&rest[start..end + 2], event)?.text());
        rest = &rest[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

fn carry_condition_holds(tree: &Json, event: &Event) -> Result<bool, Box<dyn Error>> {
    let condition = carry_step(tree)?["if"].as_str().ok_or("no if")?;
    Ok(value_of(condition, event)?.truthy())
}

fn carry_step(tree: &Json) -> Result<&Json, Box<dyn Error>> {
    tree.pointer("/jobs/required/steps")
        .and_then(Json::as_array)
        .and_then(|steps| steps.iter().find(|step| step["name"] == CARRY_VERDICT_STEP))
        .ok_or_else(|| "the required job has no carry step".into())
}

fn ignored_events() -> Vec<Event> {
    vec![
        labeled("bug", &["bug"]),
        labeled("bug", &["bug", "ci:run"]),
        edited(false, &[]),
        edited(false, &["ci:run"]),
    ]
}

fn related_events() -> Vec<Event> {
    let queue = "refs/heads/gh-readonly-queue/main/pr-7";
    vec![
        pull(true, &[]),
        pull(true, &["ci:run"]),
        pull(false, &["bug"]),
        pull(false, &["ci:run"]),
        pull(false, &["ci:auto"]),
        fork_pull(&["ci:run"]),
        fork_pull(&["ci:auto"]),
        labeled("ci:run", &["ci:run"]),
        labeled("ci:auto", &["ci:auto"]),
        edited(true, &[]),
        edited(true, &["ci:run"]),
        other("merge_group", queue),
        other("push", "refs/heads/main"),
    ]
}

#[test]
fn at_the_helper_gate_an_ignored_event_publishes_a_required_check_that_only_carries() -> TestResult {
    let tree = workflow(AT, LABEL_CONFIG)?;
    let template = tree
        .pointer("/jobs/required/name")
        .and_then(Json::as_str)
        .ok_or("no name")?;
    for event in ignored_events().iter().chain(&related_events()) {
        assert_eq!(expand(template, event)?, "Required");
    }
    for event in ignored_events() {
        let (results, verdict) = outcome(&tree, &event, &[])?;
        for (job, result) in &results {
            let expected = if job == "required" {
                "success"
            } else {
                "skipped"
            };
            assert_eq!(result, expected, "{job}");
        }
        assert_eq!(verdict.steps, carry_only());
    }
    for (index, event) in related_events().iter().enumerate() {
        let (_, verdict) = outcome(&tree, event, &[])?;
        assert!(
            !verdict.steps.iter().any(|step| step == CARRY_VERDICT_STEP),
            "{index}"
        );
        let draft = event.pull_request.as_ref().is_some_and(|pull| pull.draft);
        assert_eq!(verdict.passed, !draft, "{index}: {:?}", verdict.steps);
        if draft {
            assert_eq!(verdict.steps, [DRAFT_REASON, DRAFT_STEP], "{index}");
        }
    }
    Ok(())
}

#[test]
fn a_related_event_that_runs_the_quick_set_fails_required_when_a_lane_job_fails() -> TestResult {
    let tree = workflow(AT, LABEL_CONFIG)?;
    let events = [
        pull(false, &[]),
        pull(false, &["bug"]),
        fork_pull(&["ci:run"]),
        fork_pull(&["ci:auto"]),
        edited(true, &[]),
    ];
    for (index, event) in events.iter().enumerate() {
        let (results, verdict) = outcome(&tree, event, &["rust-lint"])?;
        assert_eq!(results["rust-lint"], "failure", "{index}");
        assert!(!verdict.passed, "{index}: {:?}", verdict.steps);
        assert!(
            !verdict.steps.iter().any(|step| step == CARRY_VERDICT_STEP),
            "{index}"
        );
    }
    Ok(())
}

#[test]
fn at_the_helper_gate_an_ignored_event_runs_neither_the_gate_step_nor_the_lenient_failure_step()
-> TestResult {
    let tree = workflow(AT, LABEL_CONFIG)?;
    for event in ignored_events() {
        let (_, verdict) = outcome(&tree, &event, &[])?;
        for step in [crate::pr_ci::GATE, crate::pr_ci::LENIENT] {
            assert!(!verdict.steps.iter().any(|name| name == step), "{step}");
        }
    }
    Ok(())
}

#[test]
fn at_the_helper_gate_the_install_steps_run_for_an_ignored_event() -> TestResult {
    let tree = workflow(AT, LABEL_CONFIG)?;
    for event in ignored_events() {
        let (_, verdict) = outcome(&tree, &event, &[])?;
        for step in install_steps() {
            assert!(verdict.steps.contains(&step), "{step}");
        }
    }
    let (_, plain) = outcome(&tree, &pull(false, &[]), &[])?;
    assert!(plain.steps.is_empty(), "{:?}", plain.steps);
    Ok(())
}

#[test]
fn at_the_helper_gate_an_ignored_event_on_a_fork_pull_request_carries_on_the_fork_runner()
-> TestResult {
    let tree = workflow(AT, RUNNERS_CONFIG)?;
    let runs_on = tree
        .pointer("/jobs/required/runs-on")
        .and_then(Json::as_str)
        .ok_or("no runs-on")?;
    for event in [
        forked(labeled("bug", &["bug"])),
        forked(edited(false, &[])),
    ] {
        let (results, verdict) = outcome(&tree, &event, &[])?;
        for (job, result) in &results {
            let expected = if job == "required" {
                "success"
            } else {
                "skipped"
            };
            assert_eq!(result, expected, "{job}");
        }
        assert_eq!(verdict.steps, carry_only());
        assert_eq!(expand(runs_on, &event)?, "ubuntu-26.04");
    }
    assert_eq!(
        expand(runs_on, &labeled("bug", &["bug"]))?,
        "ubuntu-26.04-scale-set"
    );
    Ok(())
}

#[test]
fn a_draft_pull_request_never_carries_a_verdict() -> TestResult {
    let tree = workflow(AT, LABEL_CONFIG)?;
    for event in [edited(false, &[]), labeled("bug", &["bug"])] {
        assert!(carry_condition_holds(&tree, &event)?);
        let draft = drafted(event);
        assert!(!carry_condition_holds(&tree, &draft)?);
        let (_, verdict) = outcome(&tree, &draft, &[])?;
        assert_eq!(verdict.steps, [DRAFT_REASON, DRAFT_STEP]);
        assert!(!verdict.passed);
    }
    Ok(())
}

#[test]
fn the_required_job_reads_actions_only_in_label_mode() -> TestResult {
    for (config, permissions) in [
        (LABEL_CONFIG, json!({"actions": "read", "contents": "read"})),
        (ALWAYS_CONFIG, json!({"contents": "read"})),
    ] {
        let text = render(AT, config)?;
        assert!(!text.contains("checks:"), "{config}");
        let tree = crate::yaml_tree::document(&text)?;
        assert_eq!(
            tree.pointer("/jobs/required/permissions"),
            Some(&permissions),
            "{config}"
        );
    }
    Ok(())
}

#[test]
fn every_non_draft_label_mode_real_run_executes_its_lane_job() -> TestResult {
    let events = [
        pull(false, &[]),
        pull(false, &["ci:run"]),
        pull(false, &["ci:auto"]),
        labeled("ci:run", &["ci:run"]),
        labeled("ci:auto", &["ci:auto"]),
        edited(true, &[]),
        fork_pull(&[]),
        fork_pull(&["ci:run"]),
    ];
    for (shape, lane) in [
        ("lint-test", "rust-lint"),
        ("groups", "rust-lint"),
        ("one-job", "rust"),
    ] {
        let config = format!("pr_ci = \"label\"\nshape = \"{shape}\"\n");
        let tree = workflow(AT, &config)?;
        for (index, event) in events.iter().enumerate() {
            let (results, _) = outcome(&tree, event, &[])?;
            assert_eq!(results[lane], "success", "{shape} {index}: {results:?}");
        }
    }
    Ok(())
}

#[test]
fn the_carry_step_receives_only_the_trusted_inputs() -> TestResult {
    let tree = workflow(AT, LABEL_CONFIG)?;
    let step = carry_step(&tree)?;
    assert_eq!(
        step.get("env"),
        Some(&json!({
            "GITHUB_TOKEN": "${{ github.token }}",
            "VELNOR_HEAD_SHA": "${{ github.event.pull_request.head.sha }}",
            "VELNOR_PULL_REQUEST_NUMBER": "${{ github.event.pull_request.number }}",
            "VELNOR_REQUIRED_CHECK": "Required",
        }))
    );
    let run = step["run"].as_str().ok_or("no run")?;
    assert_eq!(run, ". \"$VELNOR_EXEC\" verdict carry");
    assert!(!run.contains("${{"));
    let head = step["env"]["VELNOR_HEAD_SHA"].as_str().ok_or("no sha")?;
    assert_eq!(expand(head, &edited(false, &[]))?, HEAD);
    Ok(())
}

#[test]
fn with_pr_ci_always_the_workflow_has_no_carry_step_at_any_helper() -> TestResult {
    let at = render(AT, ALWAYS_CONFIG)?;
    let below = render(BELOW, ALWAYS_CONFIG)?;
    assert!(!at.contains(CARRY_VERDICT_STEP));
    assert!(!at.contains("checks:"));
    let tree = crate::yaml_tree::document(&at)?;
    let before = crate::yaml_tree::document(&below)?;
    for pointer in ["/jobs/required/name", "/jobs/required/if"] {
        assert_eq!(tree.pointer(pointer), before.pointer(pointer), "{pointer}");
    }
    assert_eq!(
        strings(tree.pointer("/jobs/required/needs")),
        strings(before.pointer("/jobs/required/needs"))
    );
    Ok(())
}
