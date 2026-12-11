// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value;
use velnor_model::DRAFT_GUARD_STEP;

use crate::facts::TestResult;
use crate::gate_eval::{Context, holds, runs};
use crate::pipeline::workflow;

const HEAD_SHA: &str = "${{ github.event.pull_request.head.sha || github.sha }}";
const FORK: &str = "github.event.pull_request.head.repo.full_name != github.repository";
const TOKEN: &str = "${{ (github.event_name != 'pull_request' || github.event.pull_request.head.repo.full_name == github.repository) && github.token || '' }}";

fn rendered(version: &str, blocks: bool) -> Result<Value, Box<dyn std::error::Error>> {
    rendered_with(version, &format!("cache_check_blocks = {blocks}\n"))
}

fn rendered_with(version: &str, config: &str) -> Result<Value, Box<dyn std::error::Error>> {
    let view = crate::base_save::pinned(version, config)?;
    Ok(serde_saphyr::from_str(&crate::archive::plain_invocations(
        &workflow(&view)?,
    ))?)
}

fn step_named<'a>(
    workflow: &'a Value,
    job: &str,
    name: &str,
) -> Result<&'a Value, Box<dyn std::error::Error>> {
    workflow["jobs"][job]["steps"]
        .as_array()
        .ok_or("steps")?
        .iter()
        .find(|step| step["name"] == name)
        .ok_or_else(|| format!("{job} has no {name} step").into())
}

fn check_step<'a>(workflow: &'a Value, job: &str) -> Result<&'a Value, Box<dyn std::error::Error>> {
    step_named(workflow, job, "Check cache waste")
}

fn strings(value: &Value) -> Vec<&str> {
    value
        .as_array()
        .map_or_default(|items| items.iter().filter_map(Value::as_str).collect())
}

fn admitted(value: &Value, context: &Context) -> Result<bool, Box<dyn std::error::Error>> {
    let condition = value["if"]
        .as_str()
        .and_then(|text| text.strip_prefix("${{ "))
        .and_then(|text| text.strip_suffix(" }}"))
        .ok_or("missing condition")?;
    runs(condition, context)
}

#[test]
fn both_publishing_jobs_run_the_check_run_step_on_the_head_commit_with_a_token_that_forks_do_not_get()
-> TestResult {
    let parsed = rendered("0.1.131", false)?;
    for job in ["required", "rust-trim"] {
        let step = check_step(&parsed, job)?;
        assert_eq!(
            step["run"],
            "velnor-ci report --check \"$RUNNER_TEMP/ci-metrics\" --check-run Cache",
            "{job}"
        );
        assert_eq!(step["continue-on-error"], true, "{job}");
        assert_eq!(step["env"]["VELNOR_REPORT_HEAD_SHA"], HEAD_SHA, "{job}");
        assert_eq!(step["env"]["GITHUB_TOKEN"], TOKEN, "{job}");
        assert_eq!(step["env"]["VELNOR_REPORT_PRODUCERS"], "rust", "{job}");
        let download = step_named(&parsed, job, "Download cache metrics")?;
        assert_eq!(download["continue-on-error"], true, "{job}");
    }
    Ok(())
}

#[test]
fn cache_verdicts_have_one_publisher_and_maintenance_waits_for_every_producer() -> TestResult {
    let parsed = rendered_with("0.1.131", "shape = \"lint-test\"\n")?;
    let cache = &parsed["jobs"]["cache"];
    assert_eq!(cache["name"], "Cache");
    let condition = cache["if"].as_str().ok_or("cache condition")?;
    assert!(condition.contains(FORK), "{condition}");
    assert!(condition.contains("github.event_name == 'pull_request'"), "{condition}");
    assert!(cache["permissions"]["checks"].is_null(), "{cache}");
    assert!(
        step_named(&parsed, "cache", "Download cache metrics")?["continue-on-error"].is_null()
    );
    let required = &parsed["jobs"]["required"];
    assert!(!strings(&required["needs"]).contains(&"cache"));
    assert_eq!(
        required["permissions"],
        serde_json::json!({"actions": "read", "checks": "write", "contents": "read"})
    );
    let maintenance = &parsed["jobs"]["rust-trim"];
    assert_eq!(maintenance["permissions"]["checks"], "write");
    let producers = serde_json::json!(["rust-lint", "rust-test"]);
    assert_eq!(maintenance["needs"], producers);
    assert_eq!(
        check_step(&parsed, "rust-trim")?["if"],
        "${{ !cancelled() }}"
    );
    let repo = "example/project";
    for (event, reference, head_repo, expected) in [
        ("workflow_dispatch", "refs/heads/topic", repo, (true, false)),
        ("workflow_dispatch", "refs/heads/main", repo, (false, true)),
        ("push", "refs/heads/main", repo, (false, true)),
        ("schedule", "refs/heads/main", repo, (false, true)),
        ("merge_group", "refs/heads/gh-readonly-queue/main/pr-1", repo, (true, false)),
        ("pull_request", "refs/pull/1/merge", repo, (true, false)),
        ("pull_request", "refs/pull/2/merge", "fork/project", (false, false)),
    ] {
        let context = Context::new(&[
            ("github.event_name", event),
            ("github.ref", reference),
            ("github.repository", repo),
            ("github.event.repository.default_branch", "main"),
            ("github.event.pull_request.head.repo.full_name", head_repo),
        ]);
        for name in ["Download cache metrics", "Check cache waste"] {
            let step = step_named(&parsed, "required", name)?;
            assert_eq!(
                (admitted(step, &context)?, admitted(maintenance, &context)?),
                expected,
                "{event} {reference} {head_repo}: {name}"
            );
        }
    }
    Ok(())
}

#[test]
fn only_cache_maintenance_folds_its_own_job_status_into_the_verdict() -> TestResult {
    let parsed = rendered("0.1.131", false)?;
    assert_eq!(
        check_step(&parsed, "rust-trim")?["env"]["VELNOR_REPORT_JOB_STATUS"],
        "${{ job.status }}"
    );
    assert!(check_step(&parsed, "required")?["env"]["VELNOR_REPORT_JOB_STATUS"].is_null());
    Ok(())
}

#[test]
fn a_cancelled_run_publishes_no_cache_check() -> TestResult {
    let parsed = rendered("0.1.131", false)?;
    for job in ["required", "rust-trim"] {
        for name in ["Download cache metrics", "Check cache waste"] {
            let condition = step_named(&parsed, job, name)?["if"]
                .as_str()
                .ok_or("condition")?;
            assert!(condition.contains("!cancelled()"), "{job} {name}: {condition}");
            assert!(!condition.contains("always()"), "{job} {name}: {condition}");
        }
    }
    Ok(())
}

#[test]
fn a_pull_request_without_the_run_label_still_publishes_the_cache_check() -> TestResult {
    let parsed = rendered_with("0.1.131", "pr_ci = \"label\"\n")?;
    for name in ["Download cache metrics", "Check cache waste"] {
        let condition = step_named(&parsed, "required", name)?["if"]
            .as_str()
            .ok_or("condition")?;
        assert!(!condition.contains("labels.*.name"), "{name}: {condition}");
    }
    Ok(())
}

#[test]
fn only_cache_publication_can_continue_after_helper_setup_fails() -> TestResult {
    let parsed = rendered_with("0.1.131", "pr_ci = 'label'\n")?;
    let earlier = rendered_with("0.1.129", "pr_ci = 'label'\n")?;
    let repo = "example/project";
    for (event, action, label, draft, head, reference, expected) in [
        ("pull_request", "synchronize", "", "false", repo, "refs/pull/1/merge", Some(true)),
        ("pull_request", "synchronize", "", "false", "fork/project", "refs/pull/1/merge", None),
        ("pull_request", "labeled", "ci:run", "false", repo, "refs/pull/1/merge", Some(false)),
        ("pull_request", "labeled", "ci:auto", "false", repo, "refs/pull/1/merge", Some(false)),
        ("pull_request", "labeled", "unrelated", "false", repo, "refs/pull/1/merge", Some(false)),
        ("pull_request", "labeled", "unrelated", "false", "fork/project", "refs/pull/1/merge", Some(false)),
        ("pull_request", "synchronize", "", "true", repo, "refs/pull/1/merge", Some(true)),
        ("pull_request", "labeled", "unrelated", "true", repo, "refs/pull/1/merge", None),
        ("merge_group", "", "", "", "", "refs/heads/gh-readonly-queue/main/pr-1", Some(false)),
        ("workflow_dispatch", "", "", "", "", "refs/heads/main", Some(false)),
    ] {
        let context = Context::new(&[
            ("true", "true"),
            ("github.event_name", event),
            ("github.event.action", action),
            ("github.event.label.name", label),
            ("github.event.pull_request.labels.*.name", label),
            ("github.event.pull_request.draft", draft),
            ("github.event.pull_request.state", "open"),
            ("github.event.pull_request.head.repo.full_name", head),
            ("github.event.repository.default_branch", "main"),
            ("github.repository", repo),
            ("github.ref", reference),
        ]);
        for (name, old_name) in [
            ("Resolve released helper tools", "Resolve released helper tools"),
            ("Install velnor-ci 0.1.131", "Install velnor-ci 0.1.129"),
            ("Install the released helper launcher", "Install the released helper launcher"),
        ] {
            let setup = step_named(&parsed, "required", name)?;
            let old = step_named(&earlier, "required", old_name)?;
            assert!(old["continue-on-error"].is_null(), "{event}: {old_name}");
            let optional = match &setup["continue-on-error"] {
                Value::String(expression) => {
                    let predicate = expression.trim_start_matches("${{ ").trim_end_matches(" }}");
                    holds(predicate, &context)?
                }
                value => value.as_bool().unwrap_or_default(),
            };
            let behavior = admitted(setup, &context)?.then_some(optional);
            assert_eq!(behavior, expected, "{event} {action} {label} {draft} {head}: {name}");
        }
    }
    Ok(())
}

#[test]
fn a_draft_pull_request_still_publishes_the_cache_check_when_drafts_skip_the_suite() -> TestResult {
    for config in ["skip_draft_pull_requests = true\n", "pr_ci = 'label'\n"] {
        let parsed = rendered_with("0.1.131", config)?;
        let required = &parsed["jobs"]["required"];
        let steps = required["steps"].as_array().ok_or("steps")?;
        let mut context = Context::new(&[
            ("true", "true"),
            ("github.event_name", "pull_request"),
            ("github.event.action", "synchronize"),
            ("github.event.pull_request.draft", "true"),
            ("github.event.pull_request.state", "open"),
            ("github.event.pull_request.head.repo.full_name", "example/project"),
            ("github.repository", "example/project"),
            ("github.ref", "refs/pull/1/merge"),
        ]);
        assert!(admitted(required, &context)?, "{config}");
        let index = |name: &str| {
            steps.iter().position(|step| step["name"] == name).ok_or_else(|| format!("missing {name}"))
        };
        let guard = index(DRAFT_GUARD_STEP)?;
        for name in ["Install velnor-ci 0.1.131", "Install the released helper launcher"] {
            let install = index(name)?;
            assert!(install < guard, "{config}: {name}");
            let condition = &steps[install]["if"];
            assert!(condition.is_null() || admitted(&steps[install], &context)?, "{config}: {name}");
            context.set("github.event.pull_request.head.repo.full_name", "fork/project");
            assert!(!admitted(&steps[install], &context)?, "fork draft: {name}");
            assert!(admitted(&steps[guard], &context)?, "fork draft guard");
            context.set("github.event.pull_request.draft", "false");
            assert_eq!(
                admitted(&steps[install], &context)?,
                !config.contains("label"),
                "ready fork: {name}"
            );
            context.set("github.event.pull_request.draft", "true");
            context.set("github.event.pull_request.head.repo.full_name", "example/project");
            if config.contains("label") {
                context.set("github.event.action", "labeled");
                context.set("github.event.label.name", "unrelated");
                assert!(!admitted(&steps[install], &context)?, "{name}");
                context.set("github.event.pull_request.draft", "false");
                assert!(admitted(&steps[install], &context)?, "carry needs {name}");
                context.set("github.event.pull_request.draft", "true");
                context.set("github.event.action", "synchronize");
            }
        }
        assert!(admitted(&steps[guard], &context)?, "{config}");
        assert_eq!(steps[guard]["run"], "exit 1");
        context.job_ok = false;
        for name in ["Download cache metrics", "Check cache waste"] {
            let report = index(name)?;
            assert!(report > guard, "{config}: {name}");
            assert!(admitted(&steps[report], &context)?, "{config}: {name}");
            context.set("github.event.pull_request.head.repo.full_name", "fork/project");
            assert!(!admitted(&steps[report], &context)?, "fork draft: {name}");
            context.set("github.event.pull_request.head.repo.full_name", "example/project");
            if config.contains("label") {
                context.set("github.event.action", "labeled");
                context.set("github.event.label.name", "unrelated");
                assert!(!admitted(&steps[report], &context)?, "{name}");
                context.set("github.event.action", "synchronize");
            }
        }
    }
    Ok(())
}

#[test]
fn no_job_that_holds_checks_write_runs_repository_code() -> TestResult {
    let parsed = rendered("0.1.131", false)?;
    let writers: Vec<(&String, &Value)> = parsed["jobs"]
        .as_object()
        .ok_or("jobs")?
        .iter()
        .filter(|(_, job)| job["permissions"]["checks"] == "write")
        .collect();
    let names: Vec<&str> = writers.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["required", "rust-trim"]);
    for (name, job) in writers {
        for step in job["steps"].as_array().ok_or("steps")? {
            let run = step["run"].as_str().unwrap_or_default();
            let uses = step["uses"].as_str().unwrap_or_default();
            assert!(!run.contains("cargo"), "{name}: {run}");
            assert!(!run.contains("$VELNOR_EXEC\" run "), "{name}: {run}");
            assert!(
                !uses.starts_with("./") && !uses.starts_with("actions/checkout"),
                "{name}: {uses}"
            );
        }
    }
    Ok(())
}

#[test]
fn the_cache_job_serves_every_pull_request_except_where_the_check_run_replaces_it_for_same_repository_ones()
-> TestResult {
    for (version, blocks, forks_only) in [
        ("0.1.129", false, false),
        ("0.1.131", true, false),
        ("0.1.131", false, true),
    ] {
        let parsed = rendered(version, blocks)?;
        let condition = parsed["jobs"]["cache"]["if"]
            .as_str()
            .ok_or("cache job")?;
        assert_eq!(condition.contains(FORK), forks_only, "{version} {blocks}: {condition}");
        assert_eq!(
            strings(&parsed["jobs"]["required"]["needs"]).contains(&"cache"),
            blocks,
            "{version} {blocks}"
        );
        assert_eq!(
            parsed["jobs"]
                .as_object()
                .ok_or("jobs")?
                .values()
                .any(|job| job["permissions"]["checks"].is_string()),
            forks_only,
            "{version} {blocks}"
        );
    }
    Ok(())
}

#[test]
fn only_isolated_jobs_can_publish_cache_checks() -> TestResult {
    for (config, isolated) in [
        ("", Some("ubuntu-26.04")),
        ("runner = 'ubuntu-26.04-scale-set'\ngate_runner = { labels = ['ubuntu-26.04-gate'], ephemeral = true }\n", Some("ubuntu-26.04-gate")),
        ("runner = 'ubuntu-26.04-scale-set'\n", None),
        ("runner = 'ubuntu-26.04'\nhosted = false\n", None),
        ("runner = 'ubuntu-26.04-custom'\nhosted = true\n", None),
    ] {
        let parsed = rendered_with("0.1.131", &format!("pr_ci = 'label'\n{config}"))?;
        let jobs = parsed["jobs"].as_object().ok_or("jobs")?;
        let writers: Vec<_> = jobs.iter().filter(|(_, job)| job["permissions"]["checks"] == "write").collect();
        if let Some(label) = isolated {
            let names: Vec<_> = writers.iter().map(|(name, _)| name.as_str()).collect();
            assert_eq!(names, ["required", "rust-trim"], "{config}");
            for (name, job) in writers {
                assert!(job["runs-on"].as_str().is_some_and(|runner| runner.contains(label)), "{name}: {job}");
            }
        } else {
            assert!(writers.is_empty(), "{config}: {writers:?}");
            assert!(check_step(&parsed, "required").is_err(), "{config}");
            let cache = &parsed["jobs"]["cache"];
            assert_eq!(cache["permissions"]["actions"], "read", "{config}");
            assert!(!strings(&parsed["jobs"]["required"]["needs"]).contains(&"cache"));
            let steps = cache["steps"].as_array().ok_or("steps")?;
            assert!(steps.iter().all(|step| !step["uses"].as_str().is_some_and(|action| action.starts_with("actions/checkout") || action.starts_with("./"))));
            assert_eq!(check_step(&parsed, "cache")?["run"], "velnor-ci report --check \"$RUNNER_TEMP/ci-metrics\"");
            let mut context = Context::new(&[("true", "true"), ("github.event_name", "pull_request"), ("github.event.action", "synchronize"), ("github.event.pull_request.state", "open"), ("github.event.pull_request.head.repo.full_name", "example/project"), ("github.repository", "example/project"), ("github.ref", "refs/pull/1/merge")]);
            assert!(admitted(cache, &context)?, "quick: {config}");
            context.set("github.event.pull_request.draft", "true");
            context.set("needs.rust.result", "skipped");
            assert!(admitted(cache, &context)?, "draft: {config}");
            context.set("github.event.action", "labeled");
            context.set("github.event.label.name", "unrelated");
            assert!(!admitted(cache, &context)?, "unrelated: {config}");
        }
    }
    Ok(())
}
