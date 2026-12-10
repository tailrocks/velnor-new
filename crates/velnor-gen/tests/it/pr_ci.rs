// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value as Json;
use velnor_model::RepoPath;

use crate::base_save::pinned;
use crate::events::DENY_MISE;
use crate::facts::TestResult;
use crate::pipeline::workflow;
use crate::pr_ci_sim::{Event, fork_pull, labeled, other, outcome, pull, state, strings};

mod contract;

pub(crate) const LABEL_CONFIG: &str = "pr_ci = \"label\"\nshape = \"lint-test\"\n";
pub(crate) const GATE: &str = "velnor-ci gate";
pub(crate) const LENIENT: &str = "Fail when a Rust job failed or was cancelled";
pub(crate) const DRAFT_REASON: &str = "Say why: CI is not requested on a draft pull request";
pub(crate) const DRAFT_STEP: &str =
    "Fail: CI is not requested on a draft pull request, so its jobs were skipped";
pub(crate) const QUICK_JOBS: &[&str] = &["rust-plan", "rust-lint", "policy"];
pub(crate) const FULL_JOBS: &[&str] = &["rust-test"];
pub(crate) const RESET: &str = "ci-run-label";

pub(crate) fn render(version: &str, config: &str) -> Result<String, Box<dyn std::error::Error>> {
    let mut view = pinned(version, config)?;
    for (path, text) in [("deny.toml", ""), ("mise.toml", DENY_MISE)] {
        let path = RepoPath::new(path)?;
        view.tracked_paths.insert(path.clone());
        view.files.insert(path, text.as_bytes().to_vec());
    }
    workflow(&view)
}

pub(crate) fn label_workflow() -> Result<Json, Box<dyn std::error::Error>> {
    Ok(crate::yaml_tree::document(&render(
        "0.1.88",
        LABEL_CONFIG,
    )?)?)
}

#[test]
fn an_unset_pr_ci_renders_the_same_workflow_as_always_and_none_of_the_label_machinery() -> TestResult
{
    let unset = render("0.1.88", "shape = \"lint-test\"\n")?;
    let always = render("0.1.88", "shape = \"lint-test\"\npr_ci = \"always\"\n")?;
    assert_eq!(unset, always);
    for word in ["labeled", "ci:run", "ci:auto", RESET, "draft"] {
        assert!(!unset.contains(word), "{word}");
    }
    Ok(())
}

#[test]
fn the_label_mode_starts_on_exactly_the_default_types_plus_draft_conversion_and_labeled_and_keeps_edited_for_a_base_retarget()
-> TestResult {
    let tree = label_workflow()?;
    assert_eq!(
        strings(tree.pointer("/on/pull_request/types")),
        [
            "opened",
            "synchronize",
            "reopened",
            "ready_for_review",
            "edited",
            "converted_to_draft",
            "labeled"
        ]
    );
    Ok(())
}

struct Row {
    what: &'static str,
    event: Event,
    runs: Runs,
    reset: &'static str,
}

#[derive(Clone, Copy)]
enum Runs {
    Nothing,
    Quick,
    Everything,
}

impl Runs {
    fn jobs(self) -> (Vec<&'static str>, Vec<&'static str>) {
        let everything: Vec<&str> = QUICK_JOBS
            .iter()
            .copied()
            .chain(FULL_JOBS.iter().copied())
            .collect();
        match self {
            Self::Nothing => (Vec::new(), everything),
            Self::Quick => (QUICK_JOBS.to_vec(), FULL_JOBS.to_vec()),
            Self::Everything => (everything, Vec::new()),
        }
    }

    fn required_passes(self) -> bool {
        !matches!(self, Self::Nothing)
    }

    fn required_steps(self) -> Vec<&'static str> {
        match self {
            Self::Nothing => vec![DRAFT_REASON, DRAFT_STEP],
            Self::Quick => Vec::new(),
            Self::Everything => vec![
                "Resolve released helper tools",
                "Install velnor-ci 0.1.88",
                "Install the released helper launcher",
                GATE,
            ],
        }
    }
}

fn rows() -> Vec<Row> {
    let queue = "refs/heads/gh-readonly-queue/main/pr-7";
    let row = |what, event, runs, reset| Row {
        what,
        event,
        runs,
        reset,
    };
    vec![
        row("a draft", pull(true, &[]), Runs::Nothing, "skipped"),
        row(
            "a draft that carries ci:run",
            pull(true, &["ci:run"]),
            Runs::Nothing,
            "skipped",
        ),
        row(
            "a ready pull request without a label",
            pull(false, &["bug"]),
            Runs::Quick,
            "skipped",
        ),
        row(
            "ci:run",
            pull(false, &["ci:run"]),
            Runs::Everything,
            "success",
        ),
        row(
            "ci:auto",
            pull(false, &["ci:auto"]),
            Runs::Everything,
            "skipped",
        ),
        row(
            "a fork pull request without a label",
            fork_pull(&[]),
            Runs::Everything,
            "skipped",
        ),
        row(
            "ci:run on a fork pull request",
            fork_pull(&["ci:run"]),
            Runs::Everything,
            "skipped",
        ),
        row(
            "ci:auto on a fork pull request",
            fork_pull(&["ci:auto"]),
            Runs::Everything,
            "skipped",
        ),
        row(
            "the ci:run label being added",
            labeled("ci:run", &["ci:run"]),
            Runs::Everything,
            "success",
        ),
        row(
            "the ci:auto label being added",
            labeled("ci:auto", &["ci:auto"]),
            Runs::Everything,
            "skipped",
        ),
        row(
            "a merge group",
            other("merge_group", queue),
            Runs::Everything,
            "skipped",
        ),
        row(
            "a push to main",
            other("push", "refs/heads/main"),
            Runs::Everything,
            "skipped",
        ),
    ]
}

#[test]
fn a_pull_request_runs_what_its_draft_state_and_labels_request_and_main_runs_everything()
-> TestResult {
    let tree = label_workflow()?;
    for row in rows() {
        let what = row.what;
        let (results, verdict) = outcome(&tree, &row.event, &[])?;
        let (ran, skipped) = row.runs.jobs();
        for job in ran {
            assert_eq!(state(&results, job), "success", "{what}: {job}");
        }
        for job in skipped {
            assert_eq!(state(&results, job), "skipped", "{what}: {job}");
        }
        assert_eq!(verdict.steps, row.runs.required_steps(), "{what}");
        assert_eq!(verdict.passed, row.runs.required_passes(), "{what}");
        assert_eq!(state(&results, RESET), row.reset, "{what}");
    }
    Ok(())
}

#[test]
fn a_failure_in_the_quick_set_fails_required_and_the_full_run_leaves_the_verdict_to_the_gate()
-> TestResult {
    let tree = label_workflow()?;
    for failing in [vec!["rust-lint"], vec!["rust-plan"], vec!["policy"]] {
        let (_, verdict) = outcome(&tree, &pull(false, &[]), &failing)?;
        assert!(!verdict.passed, "{failing:?}");
        assert_eq!(verdict.steps, [LENIENT], "{failing:?}");
    }
    let (_, verdict) = outcome(&tree, &pull(false, &["ci:run"]), &["rust-test"])?;
    assert!(verdict.steps.iter().any(|step| step == GATE));
    assert!(!verdict.steps.iter().any(|step| step == LENIENT));
    Ok(())
}
