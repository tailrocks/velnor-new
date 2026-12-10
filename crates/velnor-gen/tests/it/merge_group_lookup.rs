// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value as Json;

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};
use crate::pr_ci_sim::{other, outcome_chain as outcome, pull, state};

const LOOKUP: &str = "rust-merge-group";
const SHAPES: [&str; 3] = ["one-job", "lint-test", "groups"];

fn tree(shape: &str) -> Result<Json, Box<dyn Error>> {
    tree_with(shape, true)
}

fn tree_with(shape: &str, knob: bool) -> Result<Json, Box<dyn Error>> {
    let knob = if knob {
        "\n[ci]\nskip_push_after_merge_group = true\n"
    } else {
        ""
    };
    let config = format!("shape = \"{shape}\"\n{knob}");
    let mut repo = view(&["Cargo.toml", "lab/Cargo.toml"], Some(config.as_bytes()))?;
    pin_helper(&mut repo, "0.1.129")?;
    Ok(crate::yaml_tree::document(&workflow(&repo)?)?)
}

fn jobs(tree: &Json) -> Vec<(&str, &Json)> {
    tree.get("jobs")
        .and_then(Json::as_object)
        .into_iter()
        .flatten()
        .map(|(id, job)| (id.as_str(), job))
        .collect()
}

fn checks_out(job: &Json) -> bool {
    job.get("steps")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .any(|step| {
            step.get("uses")
                .and_then(Json::as_str)
                .is_some_and(|uses| uses.starts_with("actions/checkout"))
        })
}

fn scopes(job: &Json) -> Vec<(&str, &str)> {
    job.get("permissions")
        .and_then(Json::as_object)
        .into_iter()
        .flatten()
        .map(|(scope, access)| (scope.as_str(), access.as_str().unwrap_or_default()))
        .collect()
}

#[test]
fn with_the_knob_no_job_that_checks_the_code_out_holds_actions_and_the_lookup_checks_nothing_out()
-> TestResult {
    for shape in SHAPES {
        let tree = tree(shape)?;
        let all = jobs(&tree);
        let checking_out: Vec<&str> = all
            .iter()
            .filter(|(_, job)| checks_out(job))
            .map(|(id, _)| *id)
            .collect();
        assert!(!checking_out.is_empty(), "{shape}");
        for (id, job) in &all {
            if checks_out(job) {
                assert!(
                    scopes(job).iter().all(|(scope, _)| *scope != "actions"),
                    "{shape}: {id} checks the code out and holds actions"
                );
            }
        }
        let lookup = tree
            .pointer(&format!("/jobs/{LOOKUP}"))
            .ok_or("no lookup")?;
        assert!(
            !checks_out(lookup),
            "{shape}: the lookup checks the code out"
        );
        assert_eq!(
            scopes(lookup),
            [("actions", "read"), ("contents", "read")],
            "{shape}"
        );
        assert!(
            lookup
                .get("steps")
                .and_then(Json::as_array)
                .into_iter()
                .flatten()
                .any(|step| step.get("name").and_then(Json::as_str)
                    == Some("velnor-ci merge-group-passed")),
            "{shape}"
        );
    }
    Ok(())
}

#[test]
fn without_the_knob_there_is_no_lookup_job() -> TestResult {
    let mut repo = view(&["Cargo.toml", "lab/Cargo.toml"], None)?;
    pin_helper(&mut repo, "0.1.129")?;
    let tree = crate::yaml_tree::document(&workflow(&repo)?)?;
    assert!(tree.pointer(&format!("/jobs/{LOOKUP}")).is_none());
    Ok(())
}

fn first_job(tree: &Json) -> &'static str {
    if tree.pointer("/jobs/rust-plan").is_some() {
        "rust-plan"
    } else {
        "rust"
    }
}

#[test]
fn the_lookup_runs_on_a_push_to_the_default_branch_and_the_jobs_that_need_it_run_on_every_event()
-> TestResult {
    for shape in SHAPES {
        let tree = tree(shape)?;
        let first = first_job(&tree);
        let push = other("push", "refs/heads/main");
        let (results, verdict) = outcome(&tree, &push, &[])?;
        assert_eq!(state(&results, LOOKUP), "success", "{shape}");
        assert_eq!(state(&results, first), "success", "{shape}");
        assert!(verdict.passed, "{shape}");
        let (results, verdict) = outcome(&tree, &pull(false, &[]), &[])?;
        assert_eq!(state(&results, LOOKUP), "skipped", "{shape}");
        assert_eq!(state(&results, first), "success", "{shape}: {results:?}");
        assert!(verdict.passed, "{shape}");
    }
    Ok(())
}

#[test]
fn the_required_job_still_runs_and_fails_when_a_job_it_waits_for_failed() -> TestResult {
    for shape in SHAPES {
        let tree = tree(shape)?;
        let first = first_job(&tree);
        let push = other("push", "refs/heads/main");
        let (results, _) = outcome(&tree, &push, &[first])?;
        assert_eq!(state(&results, first), "failure", "{shape}");
        assert_ne!(state(&results, "required"), "skipped", "{shape}");
        let (results, verdict) = outcome(&tree, &pull(false, &[]), &[first])?;
        assert_eq!(state(&results, first), "failure", "{shape}");
        assert_ne!(state(&results, "required"), "skipped", "{shape}");
        assert!(!verdict.passed, "{shape}: {results:?}");
        let condition = tree
            .pointer("/jobs/required/if")
            .and_then(Json::as_str)
            .ok_or("no required condition")?;
        assert!(condition.contains("always()"), "{shape}: {condition}");
        assert!(!condition.contains("!cancelled()"), "{shape}: {condition}");
    }
    Ok(())
}

#[test]
fn the_knob_changes_no_job_outcome_and_no_failure_passes_required() -> TestResult {
    let events = [
        pull(false, &[]),
        pull(true, &[]),
        other("push", "refs/heads/main"),
    ];
    for shape in SHAPES {
        let (on, off) = (tree(shape)?, tree_with(shape, false)?);
        let ids: Vec<String> = jobs(&off).iter().map(|(id, _)| (*id).to_owned()).collect();
        for event in &events {
            let (results_on, verdict_on) = outcome(&on, event, &[])?;
            let (results_off, verdict_off) = outcome(&off, event, &[])?;
            for id in &ids {
                assert_eq!(
                    state(&results_on, id),
                    state(&results_off, id),
                    "{shape}: {id} on {}",
                    event.name
                );
            }
            assert_eq!(verdict_on.passed, verdict_off.passed, "{shape}");
            for id in ids.iter().filter(|id| *id != "required") {
                let failing = [id.as_str()];
                let (_, with) = outcome(&on, event, &failing)?;
                let (_, without) = outcome(&off, event, &failing)?;
                assert_eq!(
                    with.passed, without.passed,
                    "{shape}: {id} fails on {}",
                    event.name
                );
            }
        }
    }
    Ok(())
}
