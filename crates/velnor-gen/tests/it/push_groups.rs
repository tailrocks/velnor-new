// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::Value as Json;
use velnor_test_support::gh_expr::{Value, evaluate};

use crate::facts::TestResult;
use crate::image_workflow::{SAMPLES, rendered};
use crate::pr_ci::{label_workflow, render};
use crate::pr_ci_sim::{Event, context, other, pull};

pub(crate) struct Run {
    pub(crate) event: Event,
    pub(crate) id: &'static str,
    pub(crate) attempt: &'static str,
}

pub(crate) fn run(event: Event, id: &'static str, attempt: &'static str) -> Run {
    Run { event, id, attempt }
}

pub(crate) fn main_push(id: &'static str, attempt: &'static str) -> Run {
    run(other("push", "refs/heads/main"), id, attempt)
}

pub(crate) fn expanded(tree: &Json, pointer: &str, run: &Run) -> Result<String, Box<dyn std::error::Error>> {
    let template = tree
        .pointer(pointer)
        .and_then(Json::as_str)
        .ok_or_else(|| format!("no {pointer}"))?;
    let results = std::collections::BTreeMap::new();
    let base = context(&run.event, &results, &[]);
    let resolve = |path: &str| match path {
        "github.run_id" => Ok(Value::Str(run.id.to_owned())),
        "github.run_attempt" => Ok(Value::Str(run.attempt.to_owned())),
        other => base(other),
    };
    let mut out = String::new();
    let mut rest = template;
    while let Some(start) = rest.find("${{") {
        out.push_str(&rest[..start]);
        let end = start + rest[start..].find("}}").ok_or("unterminated expression")?;
        out.push_str(&evaluate(&rest[start..end + 2], &resolve)?.text());
        rest = &rest[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

fn group(tree: &Json, run: &Run) -> Result<String, Box<dyn std::error::Error>> {
    expanded(tree, "/concurrency/group", run)
}

fn assert_no_push_cancels(tree: &Json, run: &Run) -> Result<(), Box<dyn std::error::Error>> {
    if run.event.name == "push" {
        let cancel = expanded(tree, "/concurrency/cancel-in-progress", run)?;
        assert_eq!(cancel, "false", "{} {} attempt {}", run.event.git_ref, run.id, run.attempt);
    }
    Ok(())
}

fn assert_groups(
    tree: &Json,
    others: Vec<(&str, Run)>,
) -> Result<(), Box<dyn std::error::Error>> {
    let newest = group(tree, &main_push("100", "1"))?;
    assert_eq!(group(tree, &main_push("99", "1"))?, newest);
    assert_no_push_cancels(tree, &main_push("100", "1"))?;
    let mut seen = vec![("the newest push of main".to_owned(), newest)];
    for (name, run) in others {
        assert_no_push_cancels(tree, &run)?;
        let found = group(tree, &run)?;
        for (earlier, value) in &seen {
            assert_ne!(&found, value, "{name} shares a group with {earlier}");
        }
        seen.push((name.to_owned(), found));
    }
    Ok(())
}

pub(crate) fn other_runs() -> Vec<(&'static str, Run)> {
    vec![
        ("a re-run of the older main push", main_push("99", "2")),
        ("a re-run of the newest main push", main_push("100", "2")),
        ("a push of another branch", run(other("push", "refs/heads/other"), "101", "1")),
        ("a push of a tag", run(other("push", "refs/tags/v1"), "102", "1")),
        ("a pull request", run(pull(false, &[]), "103", "1")),
        (
            "a merge group",
            run(other("merge_group", "refs/heads/gh-readonly-queue/main/pr-7-abc"), "104", "1"),
        ),
    ]
}

#[test]
fn a_newer_main_push_replaces_the_pending_one_and_never_a_rerun_or_any_other_ci_event() -> TestResult
{
    let scheduled = || {
        vec![
            ("a scheduled run", run(other("schedule", "refs/heads/main"), "105", "1")),
            (
                "a dispatched run",
                run(other("workflow_dispatch", "refs/heads/main"), "106", "1"),
            ),
        ]
    };
    for tree in [
        label_workflow()?,
        crate::yaml_tree::document(&render("0.1.88", "shape = \"lint-test\"\n")?)?,
    ] {
        assert!(tree.pointer("/on/schedule").is_some() && tree.pointer("/on/workflow_dispatch").is_some());
        assert_groups(&tree, other_runs().into_iter().chain(scheduled()).collect())?;
    }
    Ok(())
}

#[test]
fn a_newer_main_push_replaces_the_pending_image_run_and_never_a_rerun_or_any_other_image_event()
-> TestResult {
    for sample in SAMPLES {
        let tree = rendered(sample)?;
        assert!(tree.pointer("/on/schedule").is_none(), "{sample}");
        assert_groups(&tree, other_runs())?;
    }
    Ok(())
}
