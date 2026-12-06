// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use serde_json::{Value as Json, json};
use velnor_model::CARRY_VERDICT_STEP;
use velnor_test_support::gh_expr::{Value, evaluate};

use crate::facts::TestResult;
use crate::pr_ci::{DRAFT_REASON, DRAFT_STEP, LABEL_CONFIG, RESET, render};
use crate::pr_ci_sim::{
    Event, context, edited, fork_pull, labeled, other, outcome, pull, state, strings,
};

const BELOW: &str = "0.1.124";
const AT: &str = "0.1.125";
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
fn below_the_helper_gate_the_required_job_is_unchanged() -> TestResult {
    let tree = workflow(BELOW, LABEL_CONFIG)?;
    let name = tree
        .pointer("/jobs/required/name")
        .and_then(Json::as_str)
        .ok_or("no name")?;
    assert!(name.contains("Required (ignored event)"), "{name}");
    let condition = tree
        .pointer("/jobs/required/if")
        .and_then(Json::as_str)
        .ok_or("no if")?;
    assert!(condition.contains("github.event.changes.base"), "{condition}");
    assert!(
        !render(BELOW, LABEL_CONFIG)?.contains(CARRY_VERDICT_STEP),
        "no carry step"
    );
    assert_eq!(
        tree.pointer("/jobs/required/permissions"),
        Some(&json!({"contents": "read"}))
    );
    Ok(())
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
    for event in related_events() {
        let (_, verdict) = outcome(&tree, &event, &[])?;
        assert!(!verdict.steps.iter().any(|step| step == CARRY_VERDICT_STEP));
    }
    Ok(())
}

#[test]
fn at_the_helper_gate_the_matrix_of_events_runs_what_it_ran_below_it() -> TestResult {
    let below = workflow(BELOW, LABEL_CONFIG)?;
    let at = workflow(AT, LABEL_CONFIG)?;
    for event in related_events() {
        let (before, before_verdict) = outcome(&below, &event, &[])?;
        let (after, after_verdict) = outcome(&at, &event, &[])?;
        let renamed: Vec<String> = before_verdict
            .steps
            .iter()
            .map(|step| step.replace(BELOW, AT))
            .collect();
        assert_eq!(after, before, "{}", event.name);
        assert_eq!(after_verdict.steps, renamed, "{}", event.name);
        assert_eq!(after_verdict.passed, before_verdict.passed, "{}", event.name);
        assert_eq!(state(&after, RESET), state(&before, RESET));
    }
    for event in ignored_events() {
        let (before, before_verdict) = outcome(&below, &event, &[])?;
        assert_eq!(state(&before, "required"), "skipped");
        assert_eq!(before_verdict.steps, Vec::<String>::new());
        let (_, after_verdict) = outcome(&at, &event, &[])?;
        assert_eq!(after_verdict.steps, carry_only());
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
fn the_required_job_reads_actions_only_at_the_gate_in_label_mode() -> TestResult {
    let expected = [
        (
            LABEL_CONFIG,
            json!({"actions": "read", "contents": "read"}),
            json!({"contents": "read"}),
        ),
        (
            ALWAYS_CONFIG,
            json!({"contents": "read"}),
            json!({"contents": "read"}),
        ),
    ];
    for (config, at_gate, below_gate) in expected {
        for (version, permissions) in [(AT, at_gate), (BELOW, below_gate)] {
            let text = render(version, config)?;
            assert!(!text.contains("checks:"), "{version}");
            let tree = crate::yaml_tree::document(&text)?;
            assert_eq!(
                tree.pointer("/jobs/required/permissions"),
                Some(&permissions),
                "{version}"
            );
        }
        let at = workflow(AT, config)?;
        let below = workflow(BELOW, config)?;
        let jobs = at["jobs"].as_object().ok_or("no jobs")?;
        for (id, job) in jobs.iter().filter(|(id, _)| id.as_str() != "required") {
            assert_eq!(
                job.get("permissions"),
                below["jobs"][id].get("permissions"),
                "{id}"
            );
        }
    }
    Ok(())
}

#[test]
fn every_non_draft_label_mode_real_run_executes_a_job_other_than_required() -> TestResult {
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
    for shape in ["lint-test", "groups", "one-job"] {
        let config = format!("pr_ci = \"label\"\nshape = \"{shape}\"\n");
        let tree = workflow(AT, &config)?;
        for event in &events {
            let (results, _) = outcome(&tree, event, &[])?;
            assert!(
                results
                    .iter()
                    .any(|(job, result)| job != "required" && result != "skipped"),
                "{shape} {}: {results:?}",
                event.name
            );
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
