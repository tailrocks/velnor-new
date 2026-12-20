// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::base_save::pinned;
use crate::facts::TestResult;
use crate::legacy_label::legacy;
use velnor_gen::expected_files;
use velnor_test_support::gh_expr::{Value, evaluate};

fn cleanup(config: &str) -> Result<String, Box<dyn std::error::Error>> {
    expected_files(&pinned("0.1.102", config)?)?
        .remove(&velnor_render::DELTA_CLEANUP_PATH)
        .ok_or_else(|| "no cleanup workflow".into())
}

#[test]
fn the_cleanup_job_may_read_the_pull_request_it_trims_and_nothing_else_extra() -> TestResult {
    // trim-deltas reads GET /pulls/{n} (and /commits/{sha}/pulls), which a private
    // repository refuses with 403 unless the token holds pull-requests: read.
    let text = cleanup("")?;
    assert!(
        text.contains(
            "    permissions:\n      actions: write\n      contents: read\n      pull-requests: read\n    cache-mode: read\n"
        ),
        "{text}"
    );
    assert!(text.contains("\npermissions: {}\n"), "{text}");
    assert_eq!(text.matches("pull-requests:").count(), 1, "{text}");
    Ok(())
}

#[test]
fn the_cleanup_job_runs_on_the_configured_runner_and_hosted_only_when_nothing_is_set() -> TestResult
{
    let configured = cleanup("runner = \"ubuntu-26.04-scale-set\"\n")?;
    assert!(
        configured.contains("    runs-on: ubuntu-26.04-scale-set\n"),
        "{configured}"
    );
    assert!(
        !configured.contains("runs-on: ubuntu-26.04\n"),
        "{configured}"
    );
    let default = cleanup("")?;
    assert!(
        default.contains(&legacy("    runs-on: ubuntu-26.04\n")),
        "{default}"
    );
    Ok(())
}

fn completed_run(
    conclusion: &'static str,
    head_repository: &'static str,
    run_id: &'static str,
) -> impl Fn(&str) -> Result<Value, String> {
    move |path: &str| match path {
        "github.event.workflow_run.event" => Ok(Value::Str("pull_request".to_owned())),
        "github.event.workflow_run.path" => Ok(Value::Str(".github/workflows/ci.yml".to_owned())),
        "github.event.workflow_run.conclusion" => Ok(Value::Str(conclusion.to_owned())),
        "github.event.workflow_run.head_repository.id" => {
            Ok(Value::Str(head_repository.to_owned()))
        }
        "github.event.workflow_run.id" => Ok(Value::Str(run_id.to_owned())),
        "github.event.workflow_run.pull_requests.0.number" => Ok(Value::Str("7".to_owned())),
        "github.event.repository.id" => Ok(Value::Str("1".to_owned())),
        other => Err(format!("unexpected context {other}")),
    }
}

#[test]
fn the_cleanup_job_starts_after_a_finished_pull_request_run_but_not_after_a_cancelled_one()
-> TestResult {
    let workflow = crate::yaml_tree::document(&cleanup("")?)?;
    let condition = workflow["jobs"]["rust-trim"]["if"]
        .as_str()
        .ok_or("the cleanup job has no condition")?;
    for (conclusion, head_repository, starts) in [
        ("success", "1", true),
        ("failure", "1", true),
        ("timed_out", "1", true),
        ("cancelled", "1", false),
        ("success", "2", false),
    ] {
        assert_eq!(
            evaluate(
                condition,
                &completed_run(conclusion, head_repository, "100")
            )?
            .truthy(),
            starts,
            "{conclusion} from repository {head_repository}: {condition}"
        );
    }
    Ok(())
}

#[test]
fn a_cancelled_run_never_replaces_a_pending_cleanup_of_its_pull_request() -> TestResult {
    let workflow = crate::yaml_tree::document(&cleanup("")?)?;
    let group = workflow["concurrency"]["group"]
        .as_str()
        .ok_or("the cleanup workflow has no concurrency group")?;
    let (prefix, expression) = group
        .split_once("${{")
        .ok_or("the concurrency group has no expression")?;
    let of = |conclusion, run_id| -> Result<String, String> {
        let value = evaluate(
            &format!("${{{{{expression}"),
            &completed_run(conclusion, "1", run_id),
        )?;
        Ok(format!("{prefix}{}", value.text()))
    };
    let finished = of("success", "100")?;
    assert_eq!(finished, of("failure", "101")?, "{group}");
    assert_ne!(of("cancelled", "102")?, finished, "{group}");
    Ok(())
}
