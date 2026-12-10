// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value as Json;
use velnor_model::CARRY_VERDICT_STEP;

use crate::facts::TestResult;
use crate::pr_ci::{GATE, render};
use crate::pr_ci_sim::{Event, edited, other, outcome, pull, state};

const BELOW: &str = "0.1.124";
const AT: &str = "0.1.125";
const CONFIGS: [&str; 4] = [
    "shape = \"lint-test\"\n",
    "shape = \"groups\"\n",
    "shape = \"one-job\"\n",
    "shape = \"lint-test\"\nskip_draft_pull_requests = true\n",
];

fn workflow(version: &str, config: &str) -> Result<Json, Box<dyn std::error::Error>> {
    Ok(crate::yaml_tree::document(&render(version, config)?)?)
}

fn drafted(mut event: Event) -> Event {
    if let Some(pull) = event.pull_request.as_mut() {
        pull.draft = true;
    }
    event
}

fn carry_only() -> Vec<String> {
    vec![
        "Resolve released helper tools".to_owned(),
        format!("Install velnor-ci {AT}"),
        "Install the released helper launcher".to_owned(),
        CARRY_VERDICT_STEP.to_owned(),
    ]
}

#[test]
fn an_edit_carries_the_verdict_only_when_it_keeps_the_base_and_the_helper_knows_how() -> TestResult {
    let queue = "refs/heads/gh-readonly-queue/main/pr-7";
    let real_runs = [
        pull(false, &[]),
        pull(true, &[]),
        edited(true, &[]),
        other("merge_group", queue),
        other("push", "refs/heads/main"),
    ];
    for config in CONFIGS {
        let below = workflow(BELOW, config)?;
        let at = workflow(AT, config)?;

        let (results, verdict) = outcome(&at, &edited(false, &[]), &[])?;
        for (job, result) in &results {
            let expected = if job == "required" { "success" } else { "skipped" };
            assert_eq!(result, expected, "{config} {job}");
        }
        assert_eq!(verdict.steps, carry_only(), "{config}");
        assert!(verdict.passed, "{config}");

        let (ran, _) = outcome(&below, &edited(false, &[]), &[])?;
        assert!(ran.iter().any(|(job, result)| job != "required" && result != "skipped"));

        for event in &real_runs {
            let (before, before_verdict) = outcome(&below, event, &[])?;
            let (after, after_verdict) = outcome(&at, event, &[])?;
            assert_eq!(after, before, "{config} {}", event.name);
            assert_eq!(after_verdict.passed, before_verdict.passed, "{config} {}", event.name);
            let is_draft = event.pull_request.as_ref().is_some_and(|pull| pull.draft);
            assert!(is_draft || after_verdict.steps.iter().any(|step| step == GATE), "{config}");
            assert!(!after_verdict.steps.iter().any(|step| step == CARRY_VERDICT_STEP));
        }
    }
    Ok(())
}

#[test]
fn a_draft_title_edit_without_draft_skipping_carries_instead_of_going_green_empty() -> TestResult {
    let tree = workflow(AT, CONFIGS[0])?;
    let (results, verdict) = outcome(&tree, &drafted(edited(false, &[])), &[])?;
    assert_eq!(state(&results, "required"), "success");
    assert_eq!(verdict.steps, carry_only());
    Ok(())
}
