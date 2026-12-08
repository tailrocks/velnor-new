// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use serde_json::Value;
use velnor_model::{JobCondition, JobId, RepoPath, TargetKind, VerdictSpec};
use velnor_rust::{Need, decide};

use super::{FILTERED, LANE_ID, PARALLEL};
use crate::facts::{TestResult, package};
use crate::feature_lanes::lane_view;
use crate::gate_eval::{Context, condition_of, holds};
use crate::pipeline::workflow;

const SELECTS: &str = "0.1.126";
const BEFORE: &str = "0.1.125";

struct Plan {
    event: &'static str,
    mode: &'static str,
    args: &'static str,
}

const PLANS: [(Plan, bool); 9] = [
    (plan("pull_request", "some", "-p package-1"), false),
    (plan("pull_request", "some", "-p package-0"), true),
    (plan("pull_request", "some", "-p package-1 -p package-0"), true),
    (plan("pull_request", "some", "-p package-00"), false),
    (plan("pull_request", "all", "--workspace"), true),
    (plan("pull_request", "none", ""), false),
    (plan("push", "some", "-p package-1"), true),
    (plan("merge_group", "some", "-p package-1"), true),
    (plan("push", "none", ""), false),
];

const fn plan(event: &'static str, mode: &'static str, args: &'static str) -> Plan {
    Plan { event, mode, args }
}

fn jobs_at(helper: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let repo = lane_view(helper, &format!("{FILTERED}{PARALLEL}"))?;
    Ok(crate::yaml_tree::document(&workflow(&repo)?)?["jobs"].clone())
}

fn jobs_in_workspace(lane: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let mut repo = lane_view(SELECTS, &format!("{lane}{PARALLEL}"))?;
    let root = RepoPath::new("Cargo.toml")?;
    let metadata = repo.rust_metadata.get_mut(&root).ok_or("no root")?;
    for (name, features) in [("package-2", vec!["local-mode"]), ("package-3", Vec::new())] {
        let manifest = format!("crates/{name}/Cargo.toml");
        let tests = [("it", TargetKind::Test, true)];
        let mut member = package(name, &manifest, &[], &tests)?;
        member.features = features.into_iter().map(str::to_owned).collect();
        metadata.members.push(member);
        repo.tracked_paths.insert(RepoPath::new(manifest)?);
    }
    Ok(crate::yaml_tree::document(&workflow(&repo)?)?["jobs"].clone())
}

fn assert_rows(jobs: &Value, rows: &[(Plan, bool)]) -> TestResult {
    let spec = spec_of(jobs)?;
    for (plan, expected) in rows {
        let label = format!("{} {} {}", plan.event, plan.mode, plan.args);
        assert_eq!(lane_runs(jobs, plan)?, *expected, "{label}");
        let ran = lane_findings(&spec, plan, "success")?;
        let skipped = lane_findings(&spec, plan, "skipped")?;
        assert!(lane_problems(&ran).is_empty(), "{label}: {}", ran.table());
        assert_eq!(
            lane_problems(&skipped).is_empty(),
            !expected,
            "{label}: {}",
            skipped.table()
        );
    }
    Ok(())
}

fn spec_of(jobs: &Value) -> Result<VerdictSpec, Box<dyn std::error::Error>> {
    let text = jobs["required"]["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .find_map(|step| step["env"]["GATE_SPEC"].as_str())
        .ok_or("no gate spec")?;
    Ok(VerdictSpec::from_text(text)?)
}

fn lane_runs(jobs: &Value, plan: &Plan) -> Result<bool, Box<dyn std::error::Error>> {
    let text = jobs[LANE_ID]["if"].as_str().ok_or("no lane condition")?;
    let condition = condition_of(&format!("if: '{}'", text.replace('\'', "''")))?;
    let reference = if plan.event == "pull_request" {
        "refs/pull/1/merge"
    } else {
        "refs/heads/main"
    };
    let context = Context::new(&[
        ("true", "true"),
        ("github.event_name", plan.event),
        ("github.ref", reference),
        ("github.event.pull_request.state", "open"),
        ("github.event.pull_request.draft", "false"),
        ("needs.rust-plan.result", "success"),
        ("needs.rust-plan.outputs.rust_root_mode", plan.mode),
        ("needs.rust-plan.outputs.rust_root_package_args", plan.args),
    ]);
    holds(&condition, &context)
}

fn need(result: &str, outputs: &[(&str, &str)]) -> Need {
    Need {
        result: Some(result.to_owned()),
        outputs: outputs
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect::<BTreeMap<_, _>>(),
    }
}

fn lane_findings(
    spec: &VerdictSpec,
    plan: &Plan,
    lane_result: &str,
) -> Result<velnor_rust::Verdict, Box<dyn std::error::Error>> {
    let mut needs = BTreeMap::new();
    for job in &spec.jobs {
        needs.insert(job.id.clone(), need("skipped", &[]));
    }
    needs.insert(
        JobId::new("rust-plan")?,
        need(
            "success",
            &[
                ("rust_root_mode", plan.mode),
                ("rust_root_package_args", plan.args),
                ("rust_root_tests", "run"),
                ("rust_tools_mode", "none"),
                ("rust_tools_package_args", ""),
                ("rust_tools_tests", "skip"),
            ],
        ),
    );
    needs.insert(JobId::new(LANE_ID)?, need(lane_result, &[]));
    Ok(decide(spec, &needs, Some(plan.event)))
}

fn lane_problems(verdict: &velnor_rust::Verdict) -> Vec<&String> {
    verdict
        .problems
        .iter()
        .filter(|problem| problem.contains(LANE_ID))
        .collect()
}

#[test]
fn a_pull_request_runs_the_lane_job_only_when_one_of_its_packages_is_selected() -> TestResult {
    let jobs = jobs_at(SELECTS)?;
    for (plan, expected) in &PLANS {
        assert_eq!(
            lane_runs(&jobs, plan)?,
            *expected,
            "{} {} {}",
            plan.event,
            plan.mode,
            plan.args
        );
    }
    Ok(())
}

#[test]
fn the_required_check_expects_the_lane_job_exactly_when_its_condition_runs_it() -> TestResult {
    let jobs = jobs_at(SELECTS)?;
    let spec = spec_of(&jobs)?;
    for (plan, expected) in &PLANS {
        let label = format!("{} {} {}", plan.event, plan.mode, plan.args);
        let ran = lane_findings(&spec, plan, "success")?;
        let skipped = lane_findings(&spec, plan, "skipped")?;
        assert_eq!(
            lane_problems(&skipped).is_empty(),
            !expected,
            "{label}: {}",
            skipped.table()
        );
        assert!(lane_problems(&ran).is_empty(), "{label}: {}", ran.table());
    }
    Ok(())
}

#[test]
fn the_required_check_names_the_lane_condition_with_its_packages() -> TestResult {
    let spec = spec_of(&jobs_at(SELECTS)?)?;
    let lane = spec
        .jobs
        .iter()
        .find(|job| job.id.as_str() == LANE_ID)
        .ok_or("the gate does not know the lane job")?;
    let packages = vec![velnor_model::PackageName::new("package-0")?];
    assert_eq!(
        lane.when,
        [JobCondition::PullRequestPackages(
            velnor_model::RootSlug::new("root")?,
            packages
        )]
    );
    Ok(())
}

#[test]
fn a_pin_before_0_1_126_keeps_the_lane_job_on_the_root_selection_alone() -> TestResult {
    let jobs = jobs_at(BEFORE)?;
    let condition = jobs[LANE_ID]["if"].as_str().ok_or("no lane condition")?;
    assert!(!condition.contains("rust_root_package_args"), "{condition}");
    let spec = spec_of(&jobs)?;
    let lane = spec
        .jobs
        .iter()
        .find(|job| job.id.as_str() == LANE_ID)
        .ok_or("the gate does not know the lane job")?;
    assert!(
        lane.when
            .iter()
            .all(|when| matches!(when, JobCondition::Lane(_))),
        "{:?}",
        lane.when
    );
    Ok(())
}

#[test]
fn a_0_1_125_pin_mirrors_the_released_helpers_plan_for_a_package_scoped_lane() -> TestResult {
    let before = jobs_at(BEFORE)?[LANE_ID]["if"]
        .as_str()
        .ok_or("no lane condition")?
        .to_owned();
    let selects = jobs_at(SELECTS)?[LANE_ID]["if"]
        .as_str()
        .ok_or("no lane condition")?
        .to_owned();
    assert_eq!(
        before,
        "${{ (github.event_name != 'pull_request' || (startsWith(github.ref, 'refs/pull/') && github.event.pull_request.state != 'closed')) && (needs.rust-plan.result == 'success' && needs.rust-plan.outputs.rust_root_mode != 'none') }}"
    );
    assert!(!before.contains("packages:"), "{before}");
    assert_eq!(
        selects,
        "${{ needs.rust-plan.outputs.rust_root_mode != 'none' && (github.event_name != 'pull_request' || (contains(format(' {0} ', needs.rust-plan.outputs.rust_root_package_args), ' -p package-0 ') || contains(format(' {0} ', needs.rust-plan.outputs.rust_root_package_args), ' --workspace '))) }}"
    );
    Ok(())
}

#[test]
fn a_lane_condition_with_a_bad_package_name_is_not_a_job_condition() {
    for text in ["packages:root:", "packages:root:a,,b", "packages:root", "packages::a"] {
        assert!(JobCondition::parse(text).is_err(), "{text}");
    }
    let parsed = JobCondition::parse("packages:root:a,b").map(|c| c.to_string());
    assert_eq!(parsed.as_deref(), Ok("packages:root:a,b"));
}

#[test]
fn a_pull_request_that_selects_only_a_crate_the_lane_lints_still_runs_the_lane() -> TestResult {
    let jobs = jobs_in_workspace(FILTERED)?;
    assert_rows(
        &jobs,
        &[
            (plan("pull_request", "some", "-p package-2"), true),
            (plan("pull_request", "some", "-p package-0"), true),
            (plan("pull_request", "some", "-p package-3"), false),
            (plan("pull_request", "some", "-p package-1"), false),
            (plan("pull_request", "all", "--workspace"), true),
        ],
    )
}

#[test]
fn a_lane_with_no_lint_or_doc_is_gated_on_its_packages_alone() -> TestResult {
    let lane = FILTERED.replace("lint = true\ndoc = true\n", "");
    let jobs = jobs_in_workspace(&lane)?;
    assert_rows(
        &jobs,
        &[
            (plan("pull_request", "some", "-p package-2"), false),
            (plan("pull_request", "some", "-p package-0"), true),
        ],
    )
}

#[test]
fn a_lane_of_two_packages_runs_when_either_is_selected() -> TestResult {
    let lane = FILTERED
        .replace("lint = true\ndoc = true\n", "")
        .replace("packages = ['package-0']", "packages = ['package-0', 'package-3']");
    let jobs = jobs_in_workspace(&lane)?;
    assert_rows(
        &jobs,
        &[
            (plan("pull_request", "some", "-p package-0"), true),
            (plan("pull_request", "some", "-p package-3"), true),
            (plan("pull_request", "some", "-p package-2"), false),
            (plan("push", "some", "-p package-2"), true),
        ],
    )
}
