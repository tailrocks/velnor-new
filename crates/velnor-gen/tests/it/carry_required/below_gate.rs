// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const PINS: [&str; 5] = ["0.1.88", "0.1.124", "0.1.125", "0.1.126", "0.1.127"];

fn required_job(version: &str) -> Result<Json, Box<dyn Error>> {
    let tree = workflow(version, LABEL_CONFIG)?;
    tree.pointer("/jobs/required")
        .cloned()
        .ok_or_else(|| "no required job".into())
}

fn steps_of(job: &Json) -> Vec<String> {
    job["steps"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|step| step["name"].as_str().map(str::to_owned))
        .collect()
}

#[test]
fn the_carry_step_starts_at_the_helper_that_names_its_pull_request() -> TestResult {
    for version in PINS {
        let text = render(version, LABEL_CONFIG)?;
        assert!(!text.contains(CARRY_VERDICT_STEP), "{version}");
        assert!(!text.contains("VELNOR_PULL_REQUEST_NUMBER"), "{version}");
    }
    assert!(render(AT, LABEL_CONFIG)?.contains(CARRY_VERDICT_STEP));
    Ok(())
}

#[test]
fn below_the_gate_the_required_job_does_not_read_actions() -> TestResult {
    for version in PINS {
        let job = required_job(version)?;
        assert_eq!(
            job["permissions"],
            json!({"contents": "read"}),
            "{version}"
        );
    }
    assert_eq!(
        required_job(AT)?["permissions"],
        json!({"actions": "read", "contents": "read"})
    );
    Ok(())
}

#[test]
fn below_the_gate_the_required_job_is_the_one_that_every_older_helper_renders() -> TestResult {
    let oldest = required_job(PINS[0])?;
    for version in &PINS[1..] {
        let job = required_job(version)?;
        for key in ["if", "name", "permissions"] {
            assert_eq!(job[key], oldest[key], "{version} {key}");
        }
        assert!(!steps_of(&job).contains(&CARRY_VERDICT_STEP.to_owned()));
    }
    Ok(())
}

#[test]
fn below_the_gate_an_ignored_event_skips_required_and_names_it_as_ignored() -> TestResult {
    for version in PINS {
        let tree = workflow(version, LABEL_CONFIG)?;
        let template = tree
            .pointer("/jobs/required/name")
            .and_then(Json::as_str)
            .ok_or("no name")?;
        for event in ignored_events() {
            let (results, _) = outcome(&tree, &event, &[])?;
            assert_eq!(results["required"], "skipped", "{version}");
            assert_eq!(
                expand(template, &event)?,
                "Required (ignored event)",
                "{version}"
            );
        }
        for event in related_events() {
            assert_eq!(expand(template, &event)?, "Required", "{version}");
        }
    }
    Ok(())
}
