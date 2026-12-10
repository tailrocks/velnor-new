// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value as Json;
use velnor_model::CARRY_VERDICT_STEP;

use crate::facts::TestResult;
use crate::pr_ci::{LABEL_CONFIG, render};
use crate::pr_ci_sim::{Event, edited, fork_pull, labeled, outcome, pull, state};

const AT: &str = "0.1.125";

fn workflow(config: &str) -> Result<Json, Box<dyn Error>> {
    Ok(crate::yaml_tree::document(&render(AT, config)?)?)
}

fn forked(mut event: Event) -> Event {
    if let Some(pull) = event.pull_request.as_mut() {
        pull.same_repository = false;
    }
    event
}

fn fork_events() -> Vec<Event> {
    vec![
        fork_pull(&[]),
        fork_pull(&["ci:run"]),
        forked(edited(false, &[])),
        forked(edited(false, &["ci:run"])),
        forked(labeled("bug", &["bug"])),
    ]
}

#[test]
fn a_fork_pull_request_event_runs_the_full_suite_and_never_carries() -> TestResult {
    let tree = workflow(LABEL_CONFIG)?;
    for event in fork_events() {
        let (results, verdict) = outcome(&tree, &event, &[])?;
        let action = event.pull_request.as_ref().map_or("", |pull| pull.action);
        assert!(
            !verdict.steps.iter().any(|step| step == CARRY_VERDICT_STEP),
            "{action}: {:?}",
            verdict.steps
        );
        assert_ne!(state(&results, "rust-lint"), "skipped", "{action}: {results:?}");
        assert!(verdict.passed, "{action}");
    }
    Ok(())
}

#[test]
fn a_fork_edit_fails_required_when_the_suite_fails_instead_of_carrying_an_old_verdict()
-> TestResult {
    let tree = workflow(LABEL_CONFIG)?;
    let (results, verdict) = outcome(&tree, &forked(edited(false, &[])), &["rust-lint"])?;
    assert_eq!(state(&results, "rust-lint"), "failure");
    assert!(!verdict.passed);
    assert!(!verdict.steps.iter().any(|step| step == CARRY_VERDICT_STEP));
    Ok(())
}

#[test]
fn a_same_repository_edit_still_carries() -> TestResult {
    let tree = workflow(LABEL_CONFIG)?;
    for event in [edited(false, &[]), labeled("bug", &["bug"])] {
        let (results, verdict) = outcome(&tree, &event, &[])?;
        assert!(verdict.steps.iter().any(|step| step == CARRY_VERDICT_STEP));
        assert_eq!(state(&results, "rust-lint"), "skipped");
    }
    let (_, synchronize) = outcome(&tree, &pull(false, &[]), &[])?;
    assert!(!synchronize.steps.iter().any(|step| step == CARRY_VERDICT_STEP));
    Ok(())
}
