// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use serde_json::{Value as Json, json};
use velnor_model::CARRY_VERDICT_STEP;
use velnor_test_support::gh_expr::{Value, evaluate};

use crate::facts::TestResult;
use crate::pr_ci::{GATE, LABEL_CONFIG, render};
use crate::pr_ci_sim::{
    Event, context, converted_to_draft, edited, fork_pull, forked, labeled, other, outcome, pull,
};

const BELOW: &str = "0.1.141";
const AT: &str = "0.1.142";
const REAL: &str = "Record the verdict for pull request 7 into release/1.x";
const CARRIED: &str = "Record a carried verdict for pull request 7 into release/1.x";
const NEITHER: &str = "Record a verdict of no pull request";
const CONFIGS: [&str; 3] = [
    LABEL_CONFIG,
    "shape = \"lint-test\"\n",
    "shape = \"lint-test\"\nskip_draft_pull_requests = true\n",
];

fn value_of(expression: &Json, event: &Event) -> Result<String, Box<dyn std::error::Error>> {
    let results = BTreeMap::new();
    let base = context(event, &results, &[]);
    let value = evaluate(expression.as_str().ok_or("no expression")?, &|path| {
        if path == "github.event.pull_request.base.ref" {
            return Ok(Value::Str("release/1.x".to_owned()));
        }
        base(path)
    })?;
    Ok(value.text())
}

fn events() -> Vec<Event> {
    let mut events = vec![
        pull(false, &[]),
        pull(false, &["ci:run"]),
        labeled("ci:run", &["ci:run"]),
        labeled("bug", &["bug", "ci:run"]),
        labeled("bug", &["bug"]),
        edited(false, &[]),
        edited(false, &["ci:run"]),
        edited(true, &["ci:run"]),
        converted_to_draft(&[]),
        fork_pull(&["ci:run"]),
        forked(edited(false, &["ci:run"])),
    ];
    let mut drafts: Vec<Event> = events.clone();
    for event in &mut drafts {
        if let Some(pull) = event.pull_request.as_mut() {
            pull.draft = true;
        }
    }
    events.extend(drafts);
    events
}

#[test]
fn the_required_job_records_first_whether_it_carries_and_for_which_pull_request_and_base() -> TestResult
{
    for config in CONFIGS {
        let tree = crate::yaml_tree::document(&render(AT, config)?)?;
        let job = tree.pointer("/jobs/required").ok_or("no required job")?;
        let record = job.pointer("/steps/0").ok_or("no steps")?;
        assert_eq!(record.get("if"), None, "{config}");
        assert_eq!(record["run"], json!("true"), "{config}");
        let mut seen = (0, 0);
        for event in events() {
            let (_, verdict) = outcome(&tree, &event, &[])?;
            let ran = |name: &str| verdict.steps.iter().any(|step| step == name);
            let name = value_of(&record["name"], &event)?;
            let minutes = value_of(&job["timeout-minutes"], &event)?;
            let carried = name == CARRIED;
            assert!(carried || name == REAL, "{config}: {name}");
            assert_eq!(minutes, if carried { "200" } else { "30" }, "{config}");
            if ran(CARRY_VERDICT_STEP) {
                seen.0 += 1;
                assert!(carried, "{config}: {name}");
            }
            if ran(GATE) {
                seen.1 += 1;
                assert!(!carried, "{config}: {name}");
            }
        }
        assert!(seen.0 > 0 && seen.1 > 0, "{config}: {seen:?}");
        for event in [
            other("push", "refs/heads/main"),
            other("merge_group", "refs/heads/gh-readonly-queue/main/pr-7"),
        ] {
            assert_eq!(value_of(&record["name"], &event)?, NEITHER, "{config}");
            assert_eq!(value_of(&job["timeout-minutes"], &event)?, "30", "{config}");
        }
    }
    Ok(())
}

#[test]
fn below_the_helper_gate_nothing_is_recorded_and_the_rest_of_the_job_is_the_same() -> TestResult {
    for config in CONFIGS {
        let below = crate::yaml_tree::document(&render(BELOW, config)?.replace(BELOW, AT))?;
        let mut at = crate::yaml_tree::document(&render(AT, config)?)?;
        let job = at
            .pointer_mut("/jobs/required")
            .and_then(Json::as_object_mut)
            .ok_or("no required job")?;
        job.insert("timeout-minutes".to_owned(), json!(30));
        job.get_mut("steps")
            .and_then(Json::as_array_mut)
            .ok_or("no steps")?
            .remove(0);
        let mut before = below.pointer("/jobs/required").cloned().ok_or("no job")?;
        let mut after = at.pointer("/jobs/required").cloned().ok_or("no job")?;
        for job in [&mut before, &mut after] {
            for step in job["steps"].as_array_mut().ok_or("no steps")? {
                step["with"] = json!(null);
                step["env"] = json!(null);
                step["uses"] = json!(null);
            }
        }
        assert_eq!(after, before, "{config}");
    }
    Ok(())
}
