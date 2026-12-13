// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::facts::TestResult;
use crate::golden::{load, samples};
use crate::pipeline::workflow;

fn job<'a>(text: &'a str, id: &str) -> Result<&'a str, String> {
    let header = format!("\n  {id}:\n");
    let start = text.find(&header).ok_or(format!("no job {id}"))? + header.len();
    let rest = &text[start..];
    Ok(rest
        .match_indices("\n  ")
        .find(|(at, _)| rest[at + 3..].chars().next().is_some_and(|c| c != ' '))
        .map_or(rest, |(at, _)| &rest[..at]))
}

#[test]
fn one_root_policy_workflow_plans_once_and_runs_the_policy_steps_in_the_rust_job() -> TestResult {
    let text = workflow(&load(&samples().join("policy-lane"))?)?;
    assert_eq!(text.matches("      - id: plan\n").count(), 1, "{text}");
    assert!(!text.contains("\n  policy:\n"), "{text}");
    let rust = job(&text, "rust")?;
    for (name, output) in [
        ("Dependency policy", "rust_deny"),
        ("Unused dependencies", "rust_machete"),
    ] {
        let step = rust
            .split(&format!("      - name: {name}\n"))
            .nth(1)
            .and_then(|rest| rest.lines().next())
            .ok_or(format!("no step {name}"))?;
        assert!(step.contains(&format!("steps.plan.outputs.{output}")), "{step}");
        assert!(step.contains("!cancelled()"), "{step}");
    }
    let required = job(&text, "required")?;
    assert!(required.contains("    needs:\n      - rust\n    if:"), "{required}");
    Ok(())
}
