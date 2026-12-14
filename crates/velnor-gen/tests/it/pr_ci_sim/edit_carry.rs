// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value as Json;
use velnor_model::CARRY_VERDICT_STEP;
use velnor_rust::LOCK_PATH;

use crate::facts::TestResult;
use crate::lint_lane::{LINT, repo as lint_repo};
use crate::lock_archive::archive_lock_at;
use crate::pr_ci::{GATE, render};
use crate::pr_ci_sim::{Event, converted_to_draft, edited, other, outcome, pull, state};

const BELOW: &str = "0.1.131";
const AT: &str = "0.1.133";
const SKIP_DRAFTS: &str = "shape = \"lint-test\"\nskip_draft_pull_requests = true\n";
const CHECK: &str = "[[lint]]\nkind = 'generated-check'\n";
const GATED_CHECK: &str = "[[lint]]\nkind = 'generated-check'\ngate_on_plan = true\n";
const CONFIGS: [&str; 6] = [
    "shape = \"lint-test\"\n",
    "shape = \"groups\"\n",
    "shape = \"one-job\"\n",
    SKIP_DRAFTS,
    CHECK,
    GATED_CHECK,
];

fn rendered(version: &str, config: &str) -> Result<String, Box<dyn std::error::Error>> {
    if !config.contains("[[lint]]") {
        return render(version, config);
    }
    let mut repo = lint_repo(&format!("{LINT}\n{config}"))?;
    crate::facts::lock_pinned_tools(&mut repo)?;
    repo.tracked_paths.insert(LOCK_PATH);
    repo.files
        .insert(LOCK_PATH, archive_lock_at(version)?.into_bytes());
    crate::pipeline::workflow(&repo)
}

fn workflow(version: &str, config: &str) -> Result<Json, Box<dyn std::error::Error>> {
    Ok(crate::yaml_tree::document(&rendered(version, config)?)?)
}

fn drafted(mut event: Event) -> Event {
    if let Some(pull) = event.pull_request.as_mut() {
        pull.draft = true;
    }
    event
}

fn fork_edited() -> Event {
    let mut event = edited(false, &[]);
    if let Some(pull) = event.pull_request.as_mut() {
        pull.same_repository = false;
    }
    event
}

fn acting(draft: bool, action: &'static str) -> Event {
    let mut event = pull(draft, &[]);
    if let Some(pull) = event.pull_request.as_mut() {
        pull.action = action;
    }
    event
}

fn is_draft(event: &Event) -> bool {
    event.pull_request.as_ref().is_some_and(|pull| pull.draft)
}

fn carry_only() -> Vec<String> {
    vec![
        "Resolve released helper tools".to_owned(),
        format!("Install velnor-ci {AT}"),
        "Install the released helper launcher".to_owned(),
        CARRY_VERDICT_STEP.to_owned(),
        "Download cache metrics".to_owned(),
        "Check cache waste".to_owned(),
    ]
}

fn carries(steps: &[String]) -> bool {
    steps.iter().any(|step| step == CARRY_VERDICT_STEP)
}

#[test]
fn an_edit_carries_the_verdict_only_when_it_keeps_the_base_and_the_helper_knows_how() -> TestResult
{
    let queue = "refs/heads/gh-readonly-queue/main/pr-7";
    let real_runs = [
        pull(false, &[]),
        pull(true, &[]),
        acting(false, "opened"),
        acting(false, "reopened"),
        acting(true, "reopened"),
        acting(false, "ready_for_review"),
        converted_to_draft(&[]),
        edited(true, &[]),
        drafted(edited(true, &[])),
        fork_edited(),
        other("merge_group", queue),
        other("push", "refs/heads/main"),
    ];
    for config in CONFIGS {
        let below_text = rendered(BELOW, config)?;
        assert!(!below_text.contains(CARRY_VERDICT_STEP), "{config}");
        let below = crate::yaml_tree::document(&below_text)?;
        let at = workflow(AT, config)?;
        let skipping = config == SKIP_DRAFTS;
        for pointer in [
            "/jobs/required/name",
            "/jobs/required/if",
            "/jobs/required/needs",
        ] {
            assert_eq!(
                at.pointer(pointer),
                below.pointer(pointer),
                "{config} {pointer}"
            );
        }

        let (results, verdict) = outcome(&at, &edited(false, &[]), &[])?;
        for (job, result) in &results {
            let expected = if job == "required" {
                "success"
            } else {
                "skipped"
            };
            assert_eq!(result, expected, "{config} {job}");
        }
        assert_eq!(verdict.steps, carry_only(), "{config}");
        assert!(verdict.passed, "{config}");

        let (old, old_verdict) = outcome(&below, &edited(false, &[]), &[])?;
        let (full, full_verdict) = outcome(&below, &pull(false, &[]), &[])?;
        assert_eq!(old, full, "{config}");
        assert_eq!(old_verdict.steps, full_verdict.steps, "{config}");
        assert!(!carries(&old_verdict.steps), "{config}");

        for event in &real_runs {
            let (before, before_verdict) = outcome(&below, event, &[])?;
            let (after, after_verdict) = outcome(&at, event, &[])?;
            let renamed: Vec<String> = before_verdict
                .steps
                .iter()
                .map(|step| step.replace(BELOW, AT))
                .collect();
            assert_eq!(after, before, "{config} {}", event.name);
            assert_eq!(after_verdict.steps, renamed, "{config} {}", event.name);
            assert_eq!(after_verdict.passed, before_verdict.passed, "{config}");
            assert!(!carries(&after_verdict.steps), "{config}");
            let gated = after_verdict.steps.iter().any(|step| step == GATE);
            assert!(
                gated || (skipping && is_draft(event)),
                "{config} {}",
                event.name
            );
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

#[test]
fn a_fork_title_edit_takes_the_gate_and_never_the_carry() -> TestResult {
    for config in CONFIGS {
        let tree = workflow(AT, config)?;
        let (results, verdict) = outcome(&tree, &fork_edited(), &[])?;
        assert!(verdict.steps.iter().any(|step| step == GATE), "{config}");
        assert!(!carries(&verdict.steps), "{config}");
        assert!(
            results
                .iter()
                .any(|(job, result)| job != "required" && result != "skipped"),
            "{config}"
        );
    }
    Ok(())
}

#[test]
fn the_lint_jobs_skip_on_a_title_edit_and_run_on_every_real_run() -> TestResult {
    for config in [CHECK, GATED_CHECK] {
        let tree = workflow(AT, config)?;
        let (results, _) = outcome(&tree, &edited(false, &[]), &[])?;
        let lints: Vec<&String> = results
            .keys()
            .filter(|job| job.starts_with("lint-"))
            .collect();
        assert!(!lints.is_empty(), "{config}");
        for job in lints {
            assert_eq!(state(&results, job), "skipped", "{config} {job}");
        }
        let (results, _) = outcome(&tree, &pull(false, &[]), &[])?;
        assert_eq!(
            state(&results, "lint-generated-check"),
            "success",
            "{config}"
        );
    }
    Ok(())
}
