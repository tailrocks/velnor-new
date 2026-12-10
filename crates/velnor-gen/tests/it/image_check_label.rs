// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use serde_json::Value as Json;
use velnor_test_support::gh_expr::evaluate;

use crate::facts::TestResult;
use crate::image_workflow::{jobs, rendered, step_named};
use crate::pr_ci_sim::{Event, context, edited, labeled, pull, simulate, state};

const CHECK: &str = "image-plain-svc-check";
const PUBLISH: &str = "image-plain-svc-publish";

fn started(tree: &Json, event: &Event) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    Ok(simulate(tree, event, &[])?
        .into_iter()
        .filter(|(_, result)| result != "skipped")
        .map(|(job, _)| job)
        .collect())
}

fn evaluated(tree: &Json, pointer: &str, event: &Event) -> Result<String, String> {
    let text = tree
        .pointer(pointer)
        .and_then(Json::as_str)
        .ok_or_else(|| format!("no {pointer}"))?;
    let results = BTreeMap::new();
    let resolve = context(event, &results, &[]);
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("${{") {
        out.push_str(&rest[..start]);
        let end = rest.find("}}").ok_or("unterminated expression")?;
        out.push_str(&evaluate(&rest[start..end + 2], &resolve)?.text());
        rest = &rest[end + 2..];
    }
    out.push_str(rest);
    Ok(out)
}

#[test]
fn image_check_label_a_pull_request_without_the_label_starts_no_image_job() -> TestResult {
    let tree = rendered("image-plain")?;
    let none: [&[&str]; 3] = [&[], &["bug"], &["ci:run"]];
    for labels in none {
        assert_eq!(started(&tree, &pull(false, labels))?, Vec::<String>::new());
    }
    assert_eq!(
        started(&tree, &labeled("bug", &["bug"]))?,
        Vec::<String>::new()
    );
    Ok(())
}

#[test]
fn image_check_label_a_pull_request_with_the_label_builds_without_pushing() -> TestResult {
    let tree = rendered("image-plain")?;
    for event in [
        pull(false, &["image-check"]),
        labeled("image-check", &["image-check"]),
    ] {
        let results = simulate(&tree, &event, &[])?;
        assert_eq!(state(&results, CHECK), "success");
        assert_eq!(state(&results, PUBLISH), "skipped");
    }
    let build = step_named(&jobs(&tree)?[CHECK], "without pushing")?;
    assert_eq!(build["with"]["push"], false);
    Ok(())
}

#[test]
fn image_check_label_an_unrelated_label_neither_builds_nor_cancels_the_run_in_progress()
-> TestResult {
    let tree = rendered("image-plain")?;
    let unrelated = labeled("bug", &["bug", "image-check"]);
    assert_eq!(started(&tree, &unrelated)?, Vec::<String>::new());
    let running = evaluated(&tree, "/concurrency/group", &pull(false, &["image-check"]))?;
    assert_eq!(
        evaluated(&tree, "/concurrency/group", &labeled("image-check", &["image-check"]))?,
        running
    );
    assert_ne!(evaluated(&tree, "/concurrency/group", &unrelated)?, running);
    assert_eq!(
        evaluated(&tree, "/concurrency/cancel-in-progress", &unrelated)?,
        "false"
    );
    assert_eq!(
        evaluated(&tree, "/concurrency/cancel-in-progress", &pull(false, &["image-check"]))?,
        "true"
    );
    Ok(())
}


pub(crate) fn the_build_gate_follows_the_label_and_the_edit(
    name: &str,
    workflow: &Json,
) -> TestResult {
    let builds: Vec<(&String, &str)> = jobs(workflow)?
        .iter()
        .filter(|(id, _)| id.ends_with("-build"))
        .map(|(id, job)| Ok((id, job["if"].as_str().ok_or("no build condition")?)))
        .collect::<Result<_, Box<dyn std::error::Error>>>()?;
    assert!(!builds.is_empty(), "{name}");
    let changes = BTreeMap::from([("image-changes".to_owned(), "failure".to_owned())]);
    let needs = ["image-changes".to_owned()];
    let label = ["image-check"];
    let cases = [
        (pull(false, &[]), false, "an unlabelled pull request"),
        (pull(false, &label), true, "a labelled synchronize"),
        (edited(true, &label), true, "a base change"),
        (edited(false, &label), false, "a title-only edit"),
    ];
    for (event, runs, what) in cases {
        for (build, condition) in &builds {
            let held = evaluate(condition, &context(&event, &changes, &needs))?.truthy();
            assert_eq!(held, runs, "{name} {build}: {what}");
        }
    }
    Ok(())
}
