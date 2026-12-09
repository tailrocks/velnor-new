// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value as Json;

use super::{
    DRAFT_REASON, DRAFT_STEP, FULL_JOBS, GATE, LABEL_CONFIG, LENIENT, QUICK_JOBS, RESET,
    LABEL_PIN, label_workflow, render,
};
use crate::facts::TestResult;
use crate::pr_ci_sim::{other, outcome, pull, state, strings};

#[test]
fn required_on_a_merge_group_or_a_push_to_main_needs_every_lane_and_allows_no_skip() -> TestResult {
    let label = label_workflow()?;
    let always = crate::yaml_tree::document(&render(LABEL_PIN, "shape = \"lint-test\"\n")?)?;
    let needs = strings(label.pointer("/jobs/required/needs"));
    let expected: Vec<String> = label
        .get("jobs")
        .and_then(Json::as_object)
        .ok_or("no jobs")?
        .keys()
        .filter(|id| !["required", "cache", "rust-trim", RESET].contains(&id.as_str()))
        .cloned()
        .collect();
    let mut sorted = needs.clone();
    sorted.sort();
    let mut expected = expected;
    expected.sort();
    assert_eq!(sorted, expected);
    assert!(!needs.iter().any(|need| need == RESET));
    assert_eq!(
        label
            .pointer("/jobs/required/steps")
            .and_then(Json::as_array)
            .map(|steps| steps
                .iter()
                .filter_map(|step| step.pointer("/env/GATE_SPEC"))
                .collect::<Vec<_>>()),
        always
            .pointer("/jobs/required/steps")
            .and_then(Json::as_array)
            .map(|steps| steps
                .iter()
                .filter_map(|step| step.pointer("/env/GATE_SPEC"))
                .collect::<Vec<_>>()),
    );
    let events = [
        other("merge_group", "refs/heads/gh-readonly-queue/main/pr-7"),
        other("push", "refs/heads/main"),
    ];
    for event in events {
        let (results, verdict) = outcome(&label, &event, &[])?;
        let (baseline, _) = outcome(&always, &event, &[])?;
        for need in &needs {
            assert_eq!(
                state(&results, need),
                state(&baseline, need),
                "{} {need}",
                event.name
            );
        }
        for job in QUICK_JOBS.iter().copied().chain(FULL_JOBS.iter().copied()) {
            assert_eq!(state(&results, job), "success", "{} {job}", event.name);
        }
        assert!(verdict.steps.iter().any(|step| step == GATE));
        assert!(!verdict.steps.iter().any(|step| step == LENIENT));
        assert!(
            !verdict
                .steps
                .iter()
                .any(|step| step == DRAFT_REASON || step == DRAFT_STEP)
        );
        let (_, failed) = outcome(&label, &event, &["rust-test"])?;
        assert!(failed.steps.iter().any(|step| step == GATE));
        assert!(!failed.steps.iter().any(|step| step == LENIENT));
    }
    Ok(())
}

#[test]
fn only_the_label_removal_job_can_write_pull_requests_and_it_runs_no_pull_request_code()
-> TestResult {
    let tree = label_workflow()?;
    let jobs = tree
        .get("jobs")
        .and_then(Json::as_object)
        .ok_or("no jobs")?;
    for (id, job) in jobs {
        let writes = job
            .pointer("/permissions/pull-requests")
            .and_then(Json::as_str)
            == Some("write");
        assert_eq!(writes, id == RESET, "{id}");
    }
    let reset = jobs.get(RESET).ok_or("no label removal job")?;
    assert_eq!(
        reset.get("permissions"),
        Some(&serde_json::json!({"pull-requests": "write"}))
    );
    assert_eq!(
        strings(reset.get("needs")),
        ["required"],
        "the removal job waits for Required and nothing else"
    );
    let steps = reset
        .get("steps")
        .and_then(Json::as_array)
        .ok_or("no steps")?;
    assert_eq!(steps.len(), 1);
    assert!(steps[0].get("uses").is_none());
    let run = steps[0].get("run").and_then(Json::as_str).ok_or("no run")?;
    assert!(run.starts_with("curl "), "{run}");
    assert!(run.contains("/labels/ci%3Arun\""), "{run}");
    assert!(
        run.ends_with("<<<\"Authorization: Bearer $GH_TOKEN\""),
        "{run}"
    );
    Ok(())
}

#[test]
fn pr_ci_label_is_refused_with_skip_draft_an_unknown_value_or_a_helper_that_does_not_know_it() {
    let refused =
        |version: &str, config: &str| render(version, config).err().map(|e| e.to_string());
    let both = refused(
        LABEL_PIN,
        "pr_ci = \"label\"\nskip_draft_pull_requests = true\n",
    );
    assert!(both.is_some_and(|text| text.contains("skip_draft_pull_requests")));
    let unknown = refused("0.1.88", "pr_ci = \"sometimes\"\n");
    assert!(unknown.is_some_and(|text| text.contains("pr_ci")));
    assert!(render(LABEL_PIN, LABEL_CONFIG).is_ok());
    assert!(render("0.1.81", "shape = \"lint-test\"\n").is_ok());
}

#[test]
fn a_one_job_workflow_lints_a_ready_pull_request_and_tests_only_on_request() -> TestResult {
    let text = render(LABEL_PIN, "pr_ci = \"label\"\nshape = \"one-job\"\n")?;
    let tree = crate::yaml_tree::document(&text)?;
    let steps = tree
        .pointer("/jobs/rust/steps")
        .and_then(Json::as_array)
        .ok_or("no steps")?;
    let gated: Vec<&str> = steps
        .iter()
        .filter(|step| {
            step.get("if")
                .and_then(Json::as_str)
                .is_some_and(|text| text.contains("ci:run"))
        })
        .filter_map(|step| step.get("name").and_then(Json::as_str))
        .collect();
    assert_ne!(gated.len(), 0);
    assert!(gated.iter().all(|name| name.contains("est")), "{gated:?}");
    for name in ["Format", "Lint"] {
        let step = steps
            .iter()
            .find(|step| step.get("name").and_then(Json::as_str) == Some(name))
            .ok_or("a lint step is missing")?;
        assert!(
            !step
                .get("if")
                .and_then(Json::as_str)
                .unwrap_or_default()
                .contains("ci:run"),
            "{name}"
        );
    }
    for (event, job, passed) in [
        (pull(true, &["ci:run"]), "skipped", false),
        (pull(false, &[]), "success", true),
    ] {
        let (results, verdict) = outcome(&tree, &event, &[])?;
        assert_eq!(state(&results, "rust"), job);
        assert_eq!(verdict.passed, passed);
    }
    Ok(())
}

#[test]
fn no_released_helper_gets_label_mode_because_none_parses_the_pr_ci_key() {
    for released in [
        "0.1.81", "0.1.82", "0.1.83", "0.1.84", "0.1.85", "0.1.86", "0.1.87",
    ] {
        let refusal = render(released, LABEL_CONFIG).err().map(|e| e.to_string());
        assert!(
            refusal.is_some_and(|text| text.contains("pin velnor-ci 0.1.88 or later")),
            "velnor-ci {released} must be refused"
        );
        assert!(
            render(released, "shape = \"lint-test\"\n").is_ok(),
            "velnor-ci {released} still renders without pr_ci"
        );
    }
}
