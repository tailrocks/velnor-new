// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::GENERATED_HEADER;
use crate::release::LINT_IGNORE;
use crate::rules::{RenderedJob, RenderedStep, Value};
use crate::steps::install_helper;
use crate::workflow::{ShellcheckMarks, yaml_job};
use crate::yaml::{Yaml, emit, entry, text};
use velnor_model::{
    CACHE_TRIM_WORKFLOW_PATH, DELTA_SWEEP_HELPER, HelperRelease, RepoPath, RunnerLabel,
    WORKFLOW_PATH,
};

pub const DELTA_CLEANUP_PATH: RepoPath = CACHE_TRIM_WORKFLOW_PATH;

// helper-gate: first in tools-v0.1.102 via d56256c182
pub const DELTA_CLEANUP_HELPER: (u64, u64, u64) = (0, 1, 102);

#[must_use]
pub fn delta_cleanup(
    helper: &HelperRelease,
    workflow: &str,
    runner: &RunnerLabel,
) -> Option<String> {
    if !helper.version().at_least(DELTA_CLEANUP_HELPER)
        || helper.version().at_least(DELTA_SWEEP_HELPER)
    {
        return None;
    }
    let job = RenderedJob {
        id: "rust-trim".to_owned(),
        condition: Some(format!(
            "${{{{ github.event.workflow_run.event == 'pull_request' && github.event.workflow_run.conclusion != 'cancelled' && github.event.workflow_run.path == '{path}' && github.event.workflow_run.head_repository.id == github.event.repository.id }}}}",
            path = WORKFLOW_PATH.as_str(),
        )),
        // The job only runs for same-repository pull requests, so the repository's own
        // runner is safe here and a private repository pays for no hosted minutes.
        runs_on: runner.as_str().to_owned(),
        timeout_minutes: 5,
        // `trim-deltas` reads GET /pulls/{n} and /commits/{sha}/pulls, which a private
        // repository answers with 403 unless the token holds `pull-requests: read`.
        permissions: vec![
            ("actions".to_owned(), "write".to_owned()),
            ("contents".to_owned(), "read".to_owned()),
            ("pull-requests".to_owned(), "read".to_owned()),
        ],
        steps: vec![
            install_helper(helper),
            RenderedStep {
                name: "Delete older PR delta entries".to_owned(),
                env: vec![
                    (
                        "GITHUB_TOKEN".to_owned(),
                        Value::Expr("${{ github.token }}".to_owned()),
                    ),
                    (
                        "RUN_ID".to_owned(),
                        Value::Expr("${{ github.event.workflow_run.id }}".to_owned()),
                    ),
                ],
                run: Some("velnor-ci cache trim-deltas --run-id \"$RUN_ID\"".to_owned()),
                ..RenderedStep::generated()
            },
        ],
        ..RenderedJob::default()
    };
    Some(crate::seal(
        GENERATED_HEADER,
        &emit(&[
            entry("name", text("Rust cache cleanup")),
            entry(
                "on",
                Yaml::Map(vec![entry(
                    "workflow_run",
                    Yaml::Noted(
                        LINT_IGNORE.to_owned(),
                        Box::new(Yaml::Map(vec![
                            entry("workflows", Yaml::Seq(vec![text(workflow)])),
                            entry("types", Yaml::Seq(vec![text("completed")]))
                        ])),
                    )
                )])
            ),
            entry("permissions", Yaml::Map(Vec::new())),
            entry(
                "concurrency",
                Yaml::Map(vec![
                    entry(
                        "group",
                        Yaml::Expr("velnor-pr-delta-cleanup-${{ github.event.workflow_run.conclusion == 'cancelled' && format('cancelled-{0}', github.event.workflow_run.id) || github.event.workflow_run.pull_requests[0].number || github.event.workflow_run.id }}".to_owned()),
                    ),
                    entry("cancel-in-progress", Yaml::Bool(false))
                ])
            ),
            entry("jobs", Yaml::Map(vec![entry("rust-trim", yaml_job(&job, ShellcheckMarks::Jobs))])),
        ])
    ))
}
