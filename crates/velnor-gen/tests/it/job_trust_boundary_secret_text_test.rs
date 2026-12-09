// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Value, json};

use crate::facts::TestResult;
use crate::job_trust_boundary::secret_job_violations;

const SPELLINGS: [(&str, &str); 14] = [
    ("plain", "${{ secrets.K }}"),
    ("no spaces", "${{secrets.K}}"),
    ("upper case", "${{ SECRETS.K }}"),
    ("an index", "${{ secrets['K'] }}"),
    ("parenthesised", "${{ (secrets).K }}"),
    ("a format call", "${{ format('{0}', secrets.K) }}"),
    ("a function chain", "${{ fromJSON(toJSON(secrets)).K }}"),
    ("a close marker inside a string literal", "${{ ' }} ' && secrets.K }}"),
    ("a close marker inside a string literal before the secret", "${{ '}}' }} ${{ secrets.K }}"),
    ("a second expression", "${{ github.sha }}-${{ secrets.K }}"),
    ("a newline inside the expression", "${{\n secrets.K }}"),
    ("an unterminated expression", "${{ secrets.K"),
    ("an unterminated expression after a closed one", "${{ github.sha }} ${{ secrets.K"),
    ("a tab inside the expression", "${{\tsecrets.K }}"),
];

const CONTROLS: [(&str, &str); 5] = [
    ("no expression", "secrets are listed in the docs"),
    ("another context", "${{ github.sha }}"),
    ("a matrix value", "${{ matrix.os }}"),
    ("an environment name outside an expression", "echo secrets.K"),
    ("an empty value", ""),
];

fn flagged(field: &str, value: &str) -> Result<Vec<String>, Box<dyn std::error::Error>> {
    let mut step = json!({"name": "carry"});
    match field {
        "run" => step["run"] = json!(format!("echo {value}")),
        "with" => step["with"] = json!({"k": value}),
        "if" => step["if"] = json!(value),
        _ => step["env"] = json!({"K": value}),
    }
    let workflow: Value = json!({"on": "push", "jobs": {"j": {"steps": [step, {"name": "build", "run": "cargo build"}]}}});
    Ok(secret_job_violations(&workflow.to_string())?)
}

#[test]
fn every_spelling_of_a_secret_reference_makes_the_job_a_violation_in_every_field() -> TestResult {
    let expected = vec!["j: references a secret and runs repository code in \"build\"".to_owned()];
    let mut missed = Vec::new();
    for field in ["env", "with", "run", "if"] {
        for (label, value) in SPELLINGS {
            let found = flagged(field, value)?;
            if found.len() != 1 || !found[0].starts_with("j: ") || !found[0].contains("\"build\"") {
                missed.push(format!("{field}: {label} -> {found:?} (expected {expected:?})"));
            }
        }
    }
    assert!(missed.is_empty(), "{} of {} spellings are not reported:\n{}", missed.len(), SPELLINGS.len() * 4, missed.join("\n"));
    Ok(())
}

#[test]
fn text_without_a_secret_expression_is_not_a_reference() -> TestResult {
    for field in ["env", "with", "run", "if"] {
        for (label, value) in CONTROLS {
            let found = flagged(field, value)?;
            assert!(found.is_empty(), "{field}: {label} must not be reported: {found:?}");
        }
    }
    Ok(())
}

#[test]
fn a_secret_in_the_workflow_env_or_in_a_job_secrets_map_reaches_the_job() -> TestResult {
    let mut missed = Vec::new();
    for (label, workflow) in [
        ("workflow env", json!({"on": "push", "env": {"K": "${{ secrets.K }}"}, "jobs": {"j": {"steps": [{"name": "build", "run": "cargo build"}]}}})),
        ("workflow env, close marker in a literal", json!({"on": "push", "env": {"K": "${{ ' }} ' && secrets.K }}"}, "jobs": {"j": {"steps": [{"name": "build", "run": "cargo build"}]}}})),
        ("inherit", json!({"on": "push", "jobs": {"j": {"uses": "./.github/workflows/x.yml", "secrets": "inherit"}}})),
    ] {
        let found = secret_job_violations(&workflow.to_string())?;
        if found.is_empty() {
            missed.push(label);
        }
    }
    assert!(missed.is_empty(), "not reported: {missed:?}");
    Ok(())
}
