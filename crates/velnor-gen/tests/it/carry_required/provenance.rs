// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const BEFORE: &str = "0.1.127";
const FROM: &str = "0.1.128";
const NUMBER: &str = "VELNOR_PULL_REQUEST_NUMBER";

fn env_of(version: &str) -> Result<Json, Box<dyn Error>> {
    let tree = workflow(version, LABEL_CONFIG)?;
    Ok(carry_step(&tree)?["env"].clone())
}

#[test]
fn the_carry_step_names_its_pull_request_only_from_the_first_helper_that_reads_it() -> TestResult {
    let trusted = json!({
        "GITHUB_TOKEN": "${{ github.token }}",
        "VELNOR_HEAD_SHA": "${{ github.event.pull_request.head.sha }}",
        "VELNOR_REQUIRED_CHECK": "Required",
    });
    assert_eq!(env_of(AT)?, trusted);
    assert_eq!(env_of(BEFORE)?, trusted);
    let mut named = trusted;
    named[NUMBER] = json!("${{ github.event.pull_request.number }}");
    assert_eq!(env_of(FROM)?, named);
    Ok(())
}

#[test]
fn the_pull_request_number_reaches_the_helper_from_the_event_for_every_ignored_event() -> TestResult {
    let env = env_of(FROM)?;
    let template = env[NUMBER].as_str().ok_or("no number")?;
    for event in ignored_events() {
        assert_eq!(expand(template, &event)?, "7");
    }
    Ok(())
}

#[test]
fn the_carry_step_keeps_its_command_and_condition_at_every_helper() -> TestResult {
    let before = workflow(BEFORE, LABEL_CONFIG)?;
    let from = workflow(FROM, LABEL_CONFIG)?;
    for key in ["run", "if", "name"] {
        assert_eq!(carry_step(&before)?[key], carry_step(&from)?[key], "{key}");
    }
    assert_eq!(
        carry_step(&from)?["run"],
        ". \"$VELNOR_EXEC\" verdict carry"
    );
    Ok(())
}
