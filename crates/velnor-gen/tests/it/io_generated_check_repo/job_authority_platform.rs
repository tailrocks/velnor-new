// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_model::RepoView;

use super::job_authority_inventory::{CI, enabled_at, generated};
use super::job_authority_routed::{HELPER, HOSTED, MAC, ROUTED, cells, jobs_of, route, rust_ci};
use crate::facts::TestResult;
use crate::trusted_events::runs_on;

const MATRIX_JOB: &str = "[[workflow]]\nfile = \"routed\"\nname = \"routed\"\nrunner = \"velnor-mac\"\nhosted = false\n\n[workflow.on]\nmerge_group = true\n\n[workflow.on.push]\nbranches = [\"main\"]\n\n[workflow.on.pull_request]\ntypes = [\"opened\"]\n\n[workflow.on.workflow_dispatch]\n\n[[workflow.job]]\nid = \"build\"\nrunner = \"${{ matrix.runner }}\"\nrunner_labels = { \"macos-15\" = true, \"velnor-arm\" = false }\npermissions = { contents = \"write\" }\n\n[workflow.job.matrix]\naxes = { runner = [\"macos-15\", \"velnor-arm\"] }\n\n[[workflow.job.step]]\nname = \"Build\"\nrun = \"echo ok\"\n";

const PLAN: &str = "rust-plan";
const PLAN_ANCHOR: &str = "needs.rust-plan.outputs.tools_anchor";
const OWN_ANCHOR: &str = "steps.toolsread.outputs.anchor";

const SCHEDULED: &str = "\n[workflow.on]\nschedule = [\"23 4 * * 1\"]\nmerge_group = true\n\n[workflow.on.push]\nbranches = [\"main\"]\n\n[workflow.on.pull_request]\ntypes = [\"opened\"]\n\n[workflow.on.workflow_dispatch]\n";
const TRUSTED_POOL: &str = "velnor-mac-trusted";

fn view_of(workflow: &str) -> Result<RepoView, Box<dyn Error>> {
    enabled_at(HELPER, &rust_ci("", true), Some(workflow), &[CI, ROUTED])
}

fn matrix_view() -> Result<RepoView, Box<dyn Error>> {
    view_of(MATRIX_JOB)
}

fn expression_of(job: &Value) -> Result<&str, Box<dyn Error>> {
    job["runs-on"]
        .as_str()
        .and_then(|text| text.strip_prefix("${{ "))
        .and_then(|text| text.strip_suffix(" }}"))
        .ok_or_else(|| "runs-on is not one expression".into())
}

#[test]
fn routing_a_matrix_publication_job_hosted_keeps_its_hosted_legs() -> TestResult {
    let (files, _) = generated(&matrix_view()?)?;
    let jobs = jobs_of(&files, ROUTED)?;
    let build = jobs.get("build").ok_or("no build job")?;
    let expression = expression_of(build)?;
    for (label, event, _) in cells() {
        assert_eq!(
            runs_on(expression, &event, &[("runner", "macos-15")])?,
            "macos-15",
            "the hosted leg on {label}"
        );
        assert_eq!(
            runs_on(expression, &event, &[("runner", "velnor-arm")])?,
            HOSTED,
            "the self-hosted leg on {label}"
        );
    }
    Ok(())
}

#[test]
fn routing_a_matrix_verification_job_fenced_keeps_its_hosted_legs() -> TestResult {
    let workflow = MATRIX_JOB.replace("contents = \"write\"", "contents = \"read\"");
    let (files, _) = generated(&view_of(&workflow)?)?;
    let jobs = jobs_of(&files, ROUTED)?;
    let build = jobs.get("build").ok_or("no build job")?;
    let expression = expression_of(build)?;
    for (label, event, fenced) in cells() {
        assert_eq!(
            runs_on(expression, &event, &[("runner", "macos-15")])?,
            "macos-15",
            "the hosted leg on {label}"
        );
        let want = if fenced == MAC { "velnor-arm" } else { HOSTED };
        assert_eq!(
            runs_on(expression, &event, &[("runner", "velnor-arm")])?,
            want,
            "the self-hosted leg on {label}"
        );
    }
    Ok(())
}

#[test]
fn routing_a_fenced_job_never_picks_the_trusted_pool_off_the_admitted_events() -> TestResult {
    let workflow = format!(
        "[[workflow]]\nfile = \"routed\"\nname = \"routed\"\nrunner = \"velnor-mac\"\nhosted = false\ntrusted_runner = \"{TRUSTED_POOL}\"\n{SCHEDULED}\n[[workflow.job]]\nid = \"check\"\npermissions = {{ contents = \"read\" }}\n\n[[workflow.job.step]]\nname = \"Check\"\nrun = \"echo ok\"\n"
    );
    let (files, _) = generated(&view_of(&workflow)?)?;
    let jobs = jobs_of(&files, ROUTED)?;
    let expression = expression_of(jobs.get("check").ok_or("no check job")?)?;
    for (label, event, fenced) in cells() {
        let want = if label == "push" {
            TRUSTED_POOL
        } else {
            fenced
        };
        assert_eq!(runs_on(expression, &event, &[])?, want, "{label}");
    }
    Ok(())
}

fn anchor_lines(job: &Value) -> String {
    job.to_string()
        .split('"')
        .filter(|part| part.contains(PLAN_ANCHOR))
        .collect::<Vec<_>>()
        .join(" | ")
}

fn mentions(job: &Value, needle: &str) -> bool {
    job.to_string().contains(needle)
}

#[test]
fn routing_a_lane_off_the_planner_platform_reads_its_own_tools_anchor() -> TestResult {
    let view = enabled_at(
        HELPER,
        &rust_ci(
            "shape = 'lint-test'\n\n[[test_lane]]\nroot = \".\"\nall_features = true\njob = \"parallel\"\nrunner = \"ubuntu-26.04\"\nhosted = true\n",
            true,
        ),
        None,
        &[CI],
    )?;
    let (files, _) = generated(&view)?;
    let ci = jobs_of(&files, CI)?;
    let plan = ci.get(PLAN).ok_or("no rust-plan job")?;
    let mut own = 0;
    for (id, job) in ci.iter().filter(|(id, _)| id.as_str() != PLAN) {
        if mentions(job, OWN_ANCHOR) {
            own += 1;
        }
        if !mentions(job, PLAN_ANCHOR) {
            continue;
        }
        for (label, event, _) in cells() {
            assert_eq!(
                route(job, &event)?,
                route(plan, &event)?,
                "{id} on {label} restores tools with an anchor read on another platform: {}",
                anchor_lines(job)
            );
        }
    }
    assert!(own > 0, "no lane reads its own anchor");
    Ok(())
}
