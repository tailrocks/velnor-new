// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;

use crate::facts::TestResult;
use crate::gate_eval::{Context, runs};

type Fallible<T> = Result<T, Box<dyn std::error::Error>>;

const HELPER: &str = "0.1.134";
const QUEUE_SKIP: &str = "[ci]\nskip_push_after_merge_group = true\n";
const EVERYTHING: &str = "on_main = \"everything\"\n";
const EXPORT: &str = "velnor-ci inputs reads export";
const UPLOAD: &str = "Upload lint-job reads";
const REQUIRE: &str = "Require lint-job reads artifact id";
const DOWNLOAD: &str = "Download lint-job reads";
const AUDIT: &str = "velnor-ci inputs audit --root .";
const SAVE: &str = "velnor-ci inputs save";

#[derive(Clone, Copy, Debug)]
struct Shape {
    config: &'static str,
    lint: &'static str,
    test: &'static str,
    build: &'static str,
}

const SPLIT: Shape = Shape {
    config: "shape = \"lint-test\"\n",
    lint: "rust-lint",
    test: "rust-test",
    build: "Test",
};
const ARCHIVE: Shape = Shape {
    config: "shape = \"groups\"\n",
    lint: "rust-lint",
    test: "rust-test",
    build: "Build the tests",
};

#[derive(Clone, Copy, Debug)]
struct Run {
    event: &'static str,
    lint_expired: bool,
    test_expired: bool,
    queue_passed: bool,
}

#[derive(Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each flag is an independent rendered job outcome"
)]
struct Outcome {
    linted: bool,
    uploaded: bool,
    built: bool,
    audited: bool,
    saved: bool,
}

fn every_run() -> Vec<Run> {
    let mut all = Vec::new();
    for lint_expired in [false, true] {
        for test_expired in [false, true] {
            for (event, queue_passed) in [
                ("push", false),
                ("push", true),
                ("schedule", false),
                ("workflow_dispatch", false),
                ("pull_request", false),
                ("merge_group", false),
            ] {
                all.push(Run {
                    event,
                    lint_expired,
                    test_expired,
                    queue_passed,
                });
            }
        }
    }
    all
}

fn jobs(shape: Shape, config: &str) -> Fallible<Value> {
    let config = format!("{}{config}", shape.config);
    let mut view = crate::pipeline::view(&["Cargo.toml"], Some(config.as_bytes()))?;
    crate::pipeline::pin_helper(&mut view, HELPER)?;
    Ok(crate::yaml_tree::document(&crate::pipeline::workflow(&view)?)?["jobs"].clone())
}

fn step_runs(job: &Value, name: &str, context: &Context) -> Fallible<bool> {
    let step = job["steps"]
        .as_array()
        .and_then(|steps| steps.iter().find(|step| step["name"] == name))
        .ok_or_else(|| format!("no step {name}"))?;
    let condition = step["if"].as_str().unwrap_or("${{ success() }}");
    let inner = condition
        .strip_prefix("${{ ")
        .and_then(|rest| rest.strip_suffix(" }}"))
        .ok_or_else(|| format!("unexpected if: {condition}"))?;
    runs(inner, context)
}

fn lane(run: Run, expired: bool) -> Context {
    let mut context = Context::new(&[
        ("github.ref", "refs/heads/main"),
        ("github.event.repository.default_branch", "main"),
        ("needs.rust-plan.outputs.rust_root_mode", "full"),
        ("steps.restored.outcome", "success"),
        ("steps.toolsverify.outcome", "success"),
    ]);
    context.set("github.event_name", run.event);
    context.set(
        "needs.rust-plan.outputs.skip_push",
        &run.queue_passed.to_string(),
    );
    context.set("steps.restored.outputs.expired", &expired.to_string());
    context.set(
        "steps.replan.outcome",
        if expired { "success" } else { "skipped" },
    );
    context
}

fn play(jobs: &Value, shape: Shape, run: Run) -> Fallible<Outcome> {
    let lint = &jobs[shape.lint];
    let context = lane(run, run.lint_expired);
    let linted = step_runs(lint, "Lint", &context)?;
    let uploaded = step_runs(lint, UPLOAD, &context)?;
    assert_eq!(step_runs(lint, EXPORT, &context)?, uploaded, "{run:?}");

    let test = &jobs[shape.test];
    let mut context = lane(run, run.test_expired);
    context.set(
        "needs.rust-lint.outputs.lint_reads_artifact_id",
        if uploaded { "77" } else { "" },
    );
    let built = step_runs(test, shape.build, &context)?;
    context.set("steps.test.outputs.built", if built { "true" } else { "" });
    context.set(
        "steps.build_1.outcome",
        if built { "success" } else { "skipped" },
    );
    let audited = step_runs(test, AUDIT, &context)?;
    for name in [REQUIRE, DOWNLOAD] {
        assert_eq!(step_runs(test, name, &context)?, audited, "{name} {run:?}");
    }
    context.set(
        "steps.audit_1.outcome",
        if audited { "success" } else { "skipped" },
    );
    Ok(Outcome {
        linted,
        uploaded,
        built,
        audited,
        saved: step_runs(test, SAVE, &context)?,
    })
}

#[test]
fn the_test_job_never_demands_lint_reads_that_the_lint_job_did_not_upload() -> TestResult {
    for shape in [SPLIT, ARCHIVE] {
        for config in [
            String::new(),
            QUEUE_SKIP.to_owned(),
            EVERYTHING.to_owned(),
            format!("{EVERYTHING}{QUEUE_SKIP}"),
        ] {
            let jobs = jobs(shape, &config)?;
            for run in every_run() {
                if run.queue_passed && !config.contains(QUEUE_SKIP) {
                    continue;
                }
                let outcome = play(&jobs, shape, run)?;
                assert!(
                    outcome.uploaded || !outcome.audited,
                    "{shape:?} {config:?} {run:?}: {outcome:?}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn an_expired_test_build_is_audited_whenever_the_lint_job_linted_and_never_saved_unaudited()
-> TestResult {
    for shape in [SPLIT, ARCHIVE] {
        for config in ["", QUEUE_SKIP] {
            let jobs = jobs(shape, config)?;
            for run in every_run() {
                if run.queue_passed && config.is_empty() {
                    continue;
                }
                let outcome = play(&jobs, shape, run)?;
                let what = format!("{shape:?} {config:?} {run:?}: {outcome:?}");
                assert_eq!(outcome.uploaded, outcome.linted, "{what}");
                let due = outcome.built && (run.event != "push" || run.test_expired);
                assert_eq!(outcome.audited, due && outcome.linted, "{what}");
                if run.event == "push" {
                    assert_eq!(
                        outcome.saved,
                        outcome.built && (outcome.audited || !due),
                        "{what}"
                    );
                }
            }
        }
    }
    Ok(())
}
