// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;

use serde_json::{Map, Value};
use velnor_model::RepoView;
use velnor_test_support::gh_expr::{Value as Expr, evaluate};

use super::job_authority_inventory::{CI, enabled_at, generated};
use super::job_authority_routed::{
    HELPER, HOSTED, MAC, ROUTED, cells, declared, is_plain, jobs_of, mixed_view, public_view, reads_a_secret, route,
    routed_view,
};
use crate::facts::TestResult;
use crate::private_sources_handoff::HANDOFF_SECTION;
use crate::trusted_events::{Event, REPOSITORY, REPOSITORY_ID};

fn hosted_view() -> Result<RepoView, Box<dyn Error>> {
    enabled_at(
        HELPER,
        &format!(
            "runner = 'ubuntu-26.04'\nhosted = true\npr_ci = 'label'\n\n{HANDOFF_SECTION}\n[ci]\nroute_by_job_authority = true\n"
        ),
        Some(&declared("routed", MAC, false, true)),
        &[CI, ROUTED],
    )
}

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
    for id in ["rust", "rust-trim", "ci-run-label"] {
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
    check(&routed, ROUTED, &["writer", "gated", "docker"])?;
    let (files, _) = generated(&public_view()?)?;
    let ci = jobs_of(&files, CI)?;
    assert!(!ci.values().any(reads_a_secret));
    check(&ci, CI, &["rust-trim", "ci-run-label"])
}

fn resolve(event: &Event, name: &str) -> Result<Expr, String> {
    let text = |value: &str| Ok(Expr::Str(value.to_owned()));
    match name {
        "github.event_name" => text(event.name),
        "github.ref" | "github.event.merge_group.head_ref" => text(event.git_ref),
        "github.repository" => text(REPOSITORY),
        "github.event.repository.id" => text(REPOSITORY_ID),
        "github.event.workflow_run.head_repository.id" => text(event.run_head_repository_id()),
        "github.sha" => text("1111111111111111111111111111111111111111"),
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

#[derive(Debug)]
struct TrimStep {
    name: String,
    lane: String,
    condition: String,
}

fn trim_steps(jobs: &BTreeMap<String, Value>) -> Result<Vec<TrimStep>, Box<dyn Error>> {
    let steps = jobs["rust-trim"]["steps"].as_array().ok_or("no steps")?;
    let mut found = Vec::new();
    for step in steps {
        let run = step["run"].as_str().unwrap_or("");
        if !run.contains(" cache verify ") && !run.contains(" cache trim ") {
            continue;
        }
        let lane = lane_of(step).ok_or("a store step names no lane")?;
        let condition = step["if"].as_str().ok_or("a store step has no condition")?;
        let condition = condition
            .strip_prefix("${{ ")
            .and_then(|rest| rest.strip_suffix(" }}"))
            .ok_or("the condition is not one expression")?;
        found.push(TrimStep {
            name: step["name"].as_str().unwrap_or("").to_owned(),
            lane: lane.to_owned(),
            condition: condition.to_owned(),
        });
    }
    Ok(found)
}

struct TrimRuns {
    ran: usize,
    skipped: usize,
    fenced_lanes: BTreeSet<String>,
    hosted_lanes: BTreeSet<String>,
}

fn trim_counts(view: &RepoView) -> Result<TrimRuns, Box<dyn Error>> {
    let (files, _) = generated(view)?;
    let jobs: BTreeMap<String, Value> = jobs_of(&files, CI)?.into_iter().collect();
    let steps = trim_steps(&jobs)?;
    assert!(
        steps.iter().any(|step| step.name.contains("sources")),
        "no sources store step: {steps:?}"
    );
    assert!(
        steps.iter().any(|step| step.name.starts_with("Verify")),
        "no verify step: {steps:?}"
    );
    let mut runs = TrimRuns {
        ran: 0,
        skipped: 0,
        fenced_lanes: BTreeSet::new(),
        hosted_lanes: BTreeSet::new(),
    };
    let push = &cells()[3].1;
    for TrimStep {
        name,
        lane,
        condition,
    } in &steps
    {
        for (label, event, _) in cells() {
            let ran = evaluate(condition, &|context: &str| resolve(&event, context))?.truthy();
            let hosted = route(&jobs[lane], &event)? == HOSTED;
            assert_eq!(ran, hosted, "{name} on {label}: {condition}");
            runs.ran += usize::from(ran);
            runs.skipped += usize::from(!ran);
        }
        let lanes = if route(&jobs[lane], push)? == HOSTED {
            &mut runs.hosted_lanes
        } else {
            &mut runs.fenced_lanes
        };
        lanes.insert(lane.clone());
    }
    Ok(runs)
}

#[test]
fn routing_rust_trim_follows_a_fenced_lane_that_saves() -> TestResult {
    let runs = trim_counts(&public_view()?)?;
    assert!(runs.ran > 0 && runs.skipped > 0 && runs.hosted_lanes.is_empty());
    Ok(())
}

#[test]
fn routing_rust_trim_follows_a_hosted_lane_that_saves() -> TestResult {
    let runs = trim_counts(&hosted_view()?)?;
    assert!(runs.ran > 0 && runs.skipped == 0 && runs.fenced_lanes.is_empty());
    Ok(())
}

#[test]
fn routing_rust_trim_follows_a_fenced_and_a_hosted_lane_together() -> TestResult {
    let runs = trim_counts(&mixed_view()?)?;
    assert!(runs.ran > 0 && runs.skipped > 0);
    assert!(
        !runs.fenced_lanes.is_empty() && !runs.hosted_lanes.is_empty(),
        "fenced {:?}, hosted {:?}",
        runs.fenced_lanes,
        runs.hosted_lanes
    );
    Ok(())
}
