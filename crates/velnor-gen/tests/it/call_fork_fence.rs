// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::declared_fixture::{TestResult, job, rendered_file};
use crate::yaml_tree::Node;
use velnor_test_support::gh_expr::{Value, evaluate};

pub(crate) const FENCE: &str = "(github.event_name != 'workflow_run' || github.event.workflow_run.head_repository.id == github.event.repository.id) && (!startsWith(github.event_name, 'pull_request') || github.event.pull_request.head.repo.full_name == github.repository) && (github.event_name != 'merge_group' || (startsWith(github.ref, 'refs/heads/gh-readonly-queue/') && github.ref == github.event.merge_group.head_ref && github.sha == github.event.merge_group.head_sha))";

const LOCAL: &str = "./.github/workflows/hand-written.yml";
const PINNED: &str =
    "tailrocks/velnor-new/.github/workflows/x.yml@0123456789abcdef0123456789abcdef01234567";
const HEAD_SHA: &str = "1111111111111111111111111111111111111111";
const BASE_SHA: &str = "2222222222222222222222222222222222222222";
const QUEUE_REF: &str =
    "refs/heads/gh-readonly-queue/main/pr-7-2222222222222222222222222222222222222222";

/// The fence, as the only condition of a call job, or its first conjunct.
pub(crate) fn fence_expression() -> String {
    format!("${{{{ {FENCE} }}}}")
}

struct Event<'a> {
    name: &'a str,
    git_ref: &'a str,
    sha: &'a str,
    merge_head_ref: Option<&'a str>,
    merge_head_sha: Option<&'a str>,
    head_repository: Option<&'a str>,
    repository: &'a str,
}

impl<'a> Event<'a> {
    fn new(name: &'a str) -> Self {
        Self {
            name,
            git_ref: "refs/heads/main",
            sha: HEAD_SHA,
            merge_head_ref: None,
            merge_head_sha: None,
            head_repository: None,
            repository: "a/b",
        }
    }

    fn merge_group(self) -> Self {
        Self {
            name: "merge_group",
            git_ref: QUEUE_REF,
            merge_head_ref: Some(QUEUE_REF),
            merge_head_sha: Some(HEAD_SHA),
            ..self
        }
    }
}

fn fence_allows(event: &Event<'_>) -> bool {
    let resolve = |name: &str| -> Result<Value, String> {
        let text = |value: &str| Ok(Value::Str(value.to_owned()));
        match name {
            "github.event_name" => text(event.name),
            "github.ref" => text(event.git_ref),
            "github.sha" => text(event.sha),
            "github.repository" => text(event.repository),
            "github.event.repository.id" => text("1"),
            "github.event.workflow_run.head_repository.id" => text("2"),
            "github.event.pull_request.head.repo.full_name" => Ok(event
                .head_repository
                .map_or(Value::Null, |head| Value::Str(head.to_owned()))),
            "github.event.merge_group.head_ref" => Ok(event
                .merge_head_ref
                .map_or(Value::Null, |value| Value::Str(value.to_owned()))),
            "github.event.merge_group.head_sha" => Ok(event
                .merge_head_sha
                .map_or(Value::Null, |value| Value::Str(value.to_owned()))),
            other => Err(format!("unknown context {other}")),
        }
    };
    evaluate(&fence_expression(), &resolve).is_ok_and(|value| value.truthy())
}

/// A callable workflow with one call job of each callee kind, one with an `if`, and a declared leaf.
fn config(on: &str) -> String {
    format!(
        "[[workflow]]\nfile = \"leaf\"\nname = \"Leaf\"\n\n[[workflow.job]]\nid = \"build\"\ntimeout_minutes = 5\n\n[[workflow.job.step]]\nname = \"Build\"\nrun = \"echo ok\"\n\n[[workflow]]\nfile = \"caller\"\nname = \"Caller\"\nrunner = \"velnor-linux-x64\"\n\n{on}\n\n[[workflow.job]]\nid = \"local\"\nuses = \"{LOCAL}\"\n\n[[workflow.job]]\nid = \"pinned\"\nuses = \"{PINNED}\"\n\n[[workflow.job]]\nid = \"declared\"\nuses = \"leaf\"\n\n[[workflow.job]]\nid = \"guarded\"\nuses = \"leaf\"\nif = \"github.ref == 'refs/heads/main'\"\n"
    )
}

#[test]
fn the_fence_lets_a_same_repository_event_through_and_stops_a_fork_pull_request() {
    for name in ["push", "workflow_dispatch", "schedule"] {
        assert!(fence_allows(&Event::new(name)), "{name}");
    }
    assert!(!QUEUE_REF.ends_with(HEAD_SHA));
    assert!(QUEUE_REF.ends_with(BASE_SHA));
    assert!(fence_allows(&Event::new("push").merge_group()));
    let fork_group = Event {
        git_ref: "refs/heads/feature",
        merge_head_ref: Some("refs/heads/feature"),
        ..Event::new("push").merge_group()
    };
    assert!(!fence_allows(&fork_group));
    let wrong_head = Event {
        merge_head_ref: Some("refs/heads/gh-readonly-queue/main/pr-7-other"),
        ..Event::new("push").merge_group()
    };
    assert!(!fence_allows(&wrong_head));
    let wrong_sha = Event {
        sha: "3333333333333333333333333333333333333333",
        ..Event::new("push").merge_group()
    };
    assert!(!fence_allows(&wrong_sha));
    for name in ["pull_request", "pull_request_target"] {
        assert!(
            fence_allows(&Event {
                head_repository: Some("a/b"),
                ..Event::new(name)
            }),
            "{name}"
        );
        assert!(
            !fence_allows(&Event {
                head_repository: Some("fork/b"),
                ..Event::new(name)
            }),
            "{name}"
        );
        assert!(
            !fence_allows(&Event::new(name)),
            "{name} from a deleted fork"
        );
    }
}

#[test]
fn a_call_job_of_every_callee_kind_in_a_callable_workflow_is_skipped_for_a_fork() -> TestResult {
    let tree = rendered_file(&config("[workflow.on]\nworkflow_call = true"), "caller")?;
    for id in ["local", "pinned", "declared"] {
        let condition = job(&tree, id)?
            .get("if")
            .and_then(Node::text)
            .ok_or_else(|| format!("{id} has no if"))?;
        assert_eq!(condition, fence_expression(), "{id}");
    }
    Ok(())
}

#[test]
fn a_declared_call_from_a_pull_request_workflow_is_skipped_for_a_fork() -> TestResult {
    let config = config("[workflow.on.pull_request]\ntypes = [\"opened\"]");
    let config = config
        .split("[[workflow.job]]\nid = \"local\"")
        .next()
        .ok_or("no jobs")?
        .to_owned()
        + "[[workflow.job]]\nid = \"declared\"\nuses = \"leaf\"\n";
    let tree = rendered_file(&config, "caller")?;
    assert_eq!(
        job(&tree, "declared")?.get("if").and_then(Node::text),
        Some(fence_expression().as_str())
    );
    Ok(())
}

#[test]
fn a_call_job_with_its_own_if_gets_one_expression_with_both_conditions() -> TestResult {
    for on in [
        "[workflow.on]\nworkflow_call = true",
        "[workflow.on.push]\nbranches = [\"main\"]",
    ] {
        let tree = rendered_file(&config(on), "caller")?;
        let condition = job(&tree, "guarded")?
            .get("if")
            .and_then(Node::text)
            .ok_or("no if")?;
        assert_eq!(
            condition,
            format!("${{{{ ({FENCE}) && (github.ref == 'refs/heads/main') }}}}"),
            "{on}"
        );
        assert_eq!(condition.matches("${{").count(), 1, "{condition}");
    }
    Ok(())
}

#[test]
fn a_workflow_level_if_joins_the_fence_on_a_call_job() -> TestResult {
    let config = config("[workflow.on.push]\nbranches = [\"main\"]").replace(
        "runner = \"velnor-linux-x64\"\n",
        "runner = \"velnor-linux-x64\"\nif = \"github.repository_owner == 'tailrocks'\"\n",
    );
    let tree = rendered_file(&config, "caller")?;
    let condition = job(&tree, "declared")?
        .get("if")
        .and_then(Node::text)
        .ok_or("no if")?;
    assert!(condition.contains(FENCE), "{condition}");
    assert!(
        condition.contains("github.repository_owner == 'tailrocks'"),
        "{condition}"
    );
    assert_eq!(condition.matches("${{").count(), 1, "{condition}");
    Ok(())
}
