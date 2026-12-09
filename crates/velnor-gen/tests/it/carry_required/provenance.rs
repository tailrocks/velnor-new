// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::*;

const NUMBER: &str = "VELNOR_PULL_REQUEST_NUMBER";

fn env_of(version: &str) -> Result<Json, Box<dyn Error>> {
    let tree = workflow(version, LABEL_CONFIG)?;
    Ok(carry_step(&tree)?["env"].clone())
}

#[test]
fn the_carry_step_names_its_pull_request() -> TestResult {
    assert_eq!(
        env_of(AT)?,
        json!({
            "GITHUB_TOKEN": "${{ github.token }}",
            "VELNOR_HEAD_SHA": "${{ github.event.pull_request.head.sha }}",
            NUMBER: "${{ github.event.pull_request.number }}",
            "VELNOR_REQUIRED_CHECK": "Required",
        })
    );
    Ok(())
}

#[test]
fn the_pull_request_number_reaches_the_helper_from_the_event_for_every_ignored_event() -> TestResult {
    let env = env_of(AT)?;
    let template = env[NUMBER].as_str().ok_or("no number")?;
    for event in ignored_events() {
        assert_eq!(expand(template, &event)?, "7");
    }
    Ok(())
}
