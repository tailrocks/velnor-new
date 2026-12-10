// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value as Json;

use crate::facts::TestResult;
use crate::pipeline::{pin_helper, view, workflow};

const SHAPES: [&str; 3] = ["one-job", "lint-test", "groups"];
const TELEMETRY: &str = "report --check";
const LANE_REPORT: &str = "report_cache_metrics";

fn tree(shape: &str) -> Result<Json, Box<dyn Error>> {
    let config = format!("shape = \"{shape}\"\n");
    let mut repo = view(&["Cargo.toml", "tools/Cargo.toml"], Some(config.as_bytes()))?;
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

fn steps(job: &Json) -> impl Iterator<Item = &Json> {
    job.get("steps")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
}

fn text<'a>(step: &'a Json, key: &str) -> &'a str {
    step.get(key).and_then(Json::as_str).unwrap_or_default()
}

fn telemetry_jobs(tree: &Json) -> Vec<&str> {
    jobs(tree)
        .into_iter()
        .filter(|(_, job)| steps(job).any(|step| text(step, "run").contains(TELEMETRY)))
        .map(|(id, _)| id)
        .collect()
}

fn lane_jobs(tree: &Json) -> Vec<(&str, &Json)> {
    jobs(tree)
        .into_iter()
        .filter(|(_, job)| steps(job).any(|step| text(step, "id") == LANE_REPORT))
        .collect()
}

fn scopes(job: &Json) -> Vec<(String, String)> {
    job.get("permissions")
        .and_then(Json::as_object)
        .into_iter()
        .flatten()
        .map(|(scope, access)| {
            (
                scope.clone(),
                access.as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

#[test]
fn the_job_that_reads_the_actions_api_for_telemetry_is_one_job_after_the_lanes_with_no_checkout()
-> TestResult {
    for shape in SHAPES {
        let tree = tree(shape)?;
        assert_eq!(telemetry_jobs(&tree), ["cache"], "{shape}");
        let cache = tree.pointer("/jobs/cache").ok_or("no cache job")?;
        assert_eq!(
            scopes(cache),
            [
                ("actions".to_owned(), "read".to_owned()),
                ("contents".to_owned(), "read".to_owned())
            ],
            "{shape}"
        );
        let lanes = lane_jobs(&tree);
        assert!(!lanes.is_empty(), "{shape}");
        let needs: Vec<&str> = cache
            .get("needs")
            .and_then(Json::as_array)
            .into_iter()
            .flatten()
            .filter_map(Json::as_str)
            .collect();
        for (id, _) in &lanes {
            assert!(needs.contains(id), "{shape}: cache does not need {id}");
        }
        for step in steps(cache) {
            let uses = text(step, "uses");
            let run = text(step, "run");
            assert!(!uses.starts_with("actions/checkout"), "{shape}: {step}");
            assert!(
                uses.is_empty()
                    || uses.starts_with("tailrocks/velnor-new/actions/setup-velnor@")
                    || uses.starts_with("actions/download-artifact@"),
                "{shape}: {uses}"
            );
            assert!(
                run.is_empty()
                    || run.starts_with("eval \"$VELNOR_HELPER_INSTALL")
                    || run.contains(". \"$VELNOR_EXEC\" report --check "),
                "{shape}: {run}"
            );
        }
    }
    Ok(())
}

#[test]
fn no_lane_job_holds_actions_read_and_its_report_step_carries_no_token() -> TestResult {
    for shape in SHAPES {
        let tree = tree(shape)?;
        for (id, job) in lane_jobs(&tree) {
            assert!(
                scopes(job).iter().all(|(scope, _)| scope != "actions"),
                "{shape}: {id} holds actions"
            );
            for step in steps(job).filter(|step| text(step, "id") == LANE_REPORT) {
                let env = step.get("env").and_then(Json::as_object);
                for name in ["GITHUB_TOKEN", "GH_TOKEN"] {
                    assert!(
                        env.is_none_or(|env| !env.contains_key(name)),
                        "{shape}: {id}"
                    );
                }
                assert!(!text(step, "run").contains(TELEMETRY), "{shape}: {id}");
            }
        }
    }
    Ok(())
}
