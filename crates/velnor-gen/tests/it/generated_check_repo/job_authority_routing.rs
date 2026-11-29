// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use serde_json::{Map, Value};
use velnor_test_support::gh_expr::{Value as Expr, evaluate};

use super::job_authority_inventory::{CI, generated};
use super::job_authority_routed::{
    HOSTED, ROUTED, cells, is_plain, jobs_of, reads_a_secret, route, routed_view,
};
use crate::facts::TestResult;
use crate::trusted_events::{Event, REPOSITORY};

fn check(jobs: &Map<String, Value>, path: &str, hosted: &[&str]) -> TestResult {
    for (id, job) in jobs {
        let publishes = hosted.contains(&id.as_str());
        if publishes {
            assert!(
                is_plain(job),
                "{path} job {id}: runs-on {} is not a plain label",
                job["runs-on"]
            );
        }
        for (label, event, fenced) in cells() {
            let want = if publishes { HOSTED } else { fenced };
            assert_eq!(route(job, &event)?, want, "{path} job {id} on {label}");
        }
    }
    Ok(())
}

#[test]
fn routing_matrix_every_event_every_job_class() -> TestResult {
    let (files, _) = generated(&routed_view()?)?;
    let ci = jobs_of(&files, CI)?;
    for id in ["rust-plan", "rust", "rust-trim", "ci-run-label"] {
        assert!(ci.contains_key(id), "no {id} in {:?}", ci.keys());
    }
    let mut publishing = vec!["rust-trim", "ci-run-label"];
    publishing.extend(
        ci.iter()
            .filter(|(_, job)| reads_a_secret(job))
            .map(|(id, _)| id.as_str()),
    );
    assert!(publishing.len() > 2, "no generated job uses a secret");
    check(&ci, CI, &publishing)?;
    let routed = jobs_of(&files, ROUTED)?;
    for id in ["plain", "writer", "gated", "docker"] {
        assert!(routed.contains_key(id), "no {id} in {:?}", routed.keys());
    }
    check(&routed, ROUTED, &["writer", "gated", "docker"])
}

fn resolve(event: &Event, name: &str) -> Result<Expr, String> {
    let text = |value: &str| Ok(Expr::Str(value.to_owned()));
    match name {
        "github.event_name" => text(event.name),
        "github.ref" => text(event.git_ref),
        "github.repository" => text(REPOSITORY),
        "github.event.repository.default_branch" => text("main"),
        "github.event.pull_request.head.repo.full_name" => Ok(event
            .head_repository
            .map_or(Expr::Null, |head| Expr::Str(head.to_owned()))),
        other if other.starts_with("steps.") => text("success"),
        other if other.starts_with("needs.") => text(
            if other.ends_with("base_save") || other.ends_with("sources_saved") {
                "true"
            } else {
                "saved"
            },
        ),
        other => Err(format!("unknown context {other}")),
    }
}

fn lane_of(step: &Value) -> Option<&str> {
    step["env"]
        .as_object()?
        .values()
        .filter_map(Value::as_str)
        .find_map(|value| value.split_once("needs.")?.1.split_once(".outputs"))
        .map(|(lane, _)| lane)
}

fn trim_steps(
    jobs: &BTreeMap<String, Value>,
) -> Result<Vec<(String, String, String)>, Box<dyn Error>> {
    let steps = jobs["rust-trim"]["steps"].as_array().ok_or("no steps")?;
    let mut found = Vec::new();
    for step in steps {
        let run = step["run"].as_str().unwrap_or("");
        if !run.contains("velnor-ci cache verify") && !run.contains("velnor-ci cache trim") {
            continue;
        }
        let lane = lane_of(step).ok_or("a store step names no lane")?;
        let condition = step["if"].as_str().ok_or("a store step has no condition")?;
        let condition = condition
            .strip_prefix("${{ ")
            .and_then(|rest| rest.strip_suffix(" }}"))
            .ok_or("the condition is not one expression")?;
        found.push((
            step["name"].as_str().unwrap_or("").to_owned(),
            lane.to_owned(),
            condition.to_owned(),
        ));
    }
    Ok(found)
}

#[test]
fn routing_rust_trim_verifies_and_trims_only_what_a_hosted_job_saved() -> TestResult {
    let (files, _) = generated(&routed_view()?)?;
    let jobs: BTreeMap<String, Value> = jobs_of(&files, CI)?.into_iter().collect();
    let steps = trim_steps(&jobs)?;
    assert!(
        steps.iter().any(|(name, ..)| name.contains("sources")),
        "no sources store step: {steps:?}"
    );
    assert!(
        steps.iter().any(|(name, ..)| name.starts_with("Verify")),
        "no verify step: {steps:?}"
    );
    let (mut ran_when_hosted, mut skipped_on_the_host) = (0, 0);
    for (name, lane, condition) in &steps {
        for (label, event, _) in cells() {
            let ran = evaluate(condition, &|context: &str| resolve(&event, context))?.truthy();
            let hosted = route(&jobs[lane], &event)? == HOSTED;
            assert_eq!(ran, hosted, "{name} on {label}: {condition}");
            ran_when_hosted += usize::from(ran);
            skipped_on_the_host += usize::from(!ran);
        }
    }
    assert!(ran_when_hosted > 0 && skipped_on_the_host > 0);
    Ok(())
}
