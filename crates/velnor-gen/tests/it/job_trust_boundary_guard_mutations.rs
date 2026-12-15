// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;

use serde_json::{Value, json};

use crate::io::TestResult;
use crate::job_trust_boundary::{exception_differences, exception_verdict, violations};
use crate::job_trust_boundary_exceptions::{entries, guard, workflow_verdict};

type Change = Box<dyn Fn(&mut Value) -> TestResult>;

fn ruleset_step_mut(workflow: &mut Value) -> Result<&mut Value, Box<dyn std::error::Error>> {
    let steps = workflow["jobs"]["tag-ruleset-drift"]["steps"].as_array_mut().ok_or("steps")?;
    steps
        .iter_mut()
        .find(|step| step["run"] == "node scripts/tag-ruleset-drift.mjs")
        .ok_or_else(|| "step".into())
}

#[test]
fn ruleset_exceptions_require_the_original_job() -> TestResult {
    for entry in entries().filter(|entry| entry.job == "tag-ruleset-drift") {
        let (workflows, file) = crate::job_trust_boundary_view::workflow_location(entry.workflow).ok_or("workflow")?;
        let workflow = crate::yaml_tree::document(&fs::read_to_string(workflows.join(file))?)?;
        assert!(guard(&workflow, entry, &workflows), "{}", entry.workflow);
        let cases: Vec<(&str, Change)> = vec![
            ("run", Box::new(|w| { ruleset_step_mut(w)?["run"] = json!("node scripts/attacker.mjs"); Ok(()) })),
            ("job condition", Box::new(|w| { w["jobs"]["tag-ruleset-drift"]["if"] = json!("${{ always() }}"); Ok(()) })),
            ("step condition", Box::new(|w| { ruleset_step_mut(w)?["if"] = json!("${{ always() }}"); Ok(()) })),
            ("step node preload", Box::new(|w| { ruleset_step_mut(w)?["env"]["NODE_OPTIONS"] = json!("--require ./scripts/preload.js"); Ok(()) })),
            ("workflow node preload", Box::new(|w| { w["env"]["NODE_OPTIONS"] = json!("--require ./scripts/preload.js"); Ok(()) })),
            ("job node preload", Box::new(|w| { w["jobs"]["tag-ruleset-drift"]["env"]["NODE_OPTIONS"] = json!("--require ./scripts/preload.js"); Ok(()) })),
            ("shell", Box::new(|w| { ruleset_step_mut(w)?["shell"] = json!("./scripts/shell {0}"); Ok(()) })),
            ("inherited write-all", Box::new(|w| {
                w["jobs"]["tag-ruleset-drift"].as_object_mut().ok_or("job")?.remove("permissions");
                w["permissions"] = json!("write-all");
                Ok(())
            })),
            ("write permission", Box::new(|w| { w["jobs"]["tag-ruleset-drift"]["permissions"]["contents"] = json!("write"); Ok(()) })),
        ];
        for (label, change) in cases {
            let mut changed = workflow.clone();
            change(&mut changed)?;
            assert!(!guard(&changed, entry, &workflows), "{} {:?}: {label}", entry.workflow, entry.class);
        }
    }
    Ok(())
}

#[test]
fn required_exceptions_reject_injected_repository_code() -> TestResult {
    for entry in entries().filter(|entry| entry.job == "required") {
        let (workflows, file) = crate::job_trust_boundary_view::workflow_location(entry.workflow).ok_or("workflow")?;
        let text = fs::read_to_string(workflows.join(file))?;
        let workflow = crate::yaml_tree::document(&text)?;
        assert!(guard(&workflow, entry, &workflows), "{}", entry.workflow);
        assert!(violations(&text)?.iter().any(|line| line.starts_with("required:")), "{}", entry.workflow);
        let mut changed = workflow.clone();
        changed["jobs"]["required"]["steps"].as_array_mut().ok_or("steps")?.push(json!({"name": "Injected build", "run": "cargo build"}));
        assert!(!guard(&changed, entry, &workflows), "{}", entry.workflow);
        let error = workflow_verdict(entry.workflow, &changed, &workflows).err().ok_or("mutated Required job was accepted")?;
        assert!(error.contains("required"), "{}: {error}", entry.workflow);
    }
    Ok(())
}

#[test]
fn listed_violation_that_disappears_is_stale() -> TestResult {
    crate::job_trust_boundary_helpers::command_layer_only(|| -> TestResult {
        let original = "jobs:\n  j:\n    steps:\n      - name: build\n        run: cargo build\n      - name: publish\n        env:\n          GITHUB_TOKEN: ${{ github.token }}\n        run: 'true'\n";
        let listed: BTreeSet<_> = ["j: \"publish\" carries a token".to_owned()].into();
        let found: BTreeSet<_> = violations(original)?.into_iter().collect();
        assert_eq!(
            exception_differences(&found, &listed, &listed),
            (vec![], vec![])
        );
        let changed = original.replace("run: cargo build", "run: 'true'");
        let found: BTreeSet<_> = violations(&changed)?.into_iter().collect();
        assert_eq!(
            exception_differences(&found, &listed, &listed).1,
            vec![listed.first().ok_or("entry")?]
        );
        Ok(())
    })
}

fn set(items: &[&str]) -> BTreeSet<String> {
    items.iter().map(|item| (*item).to_owned()).collect()
}

#[test]
fn stale_listed_entry_fails_the_shared_verdict() -> TestResult {
    let error = exception_verdict(&set(&[]), &set(&["j: \"x\" carries a token"]), &set(&[]))
        .err()
        .ok_or("a stale listed entry must fail")?;
    assert!(
        error.contains("listed exceptions that no longer occur")
            && error.contains("j: \\\"x\\\" carries a token"),
        "{error}"
    );
    Ok(())
}

#[test]
fn unlisted_violation_fails_the_shared_verdict() -> TestResult {
    let error = exception_verdict(&set(&["j: \"y\" carries a token"]), &set(&[]), &set(&[]))
        .err()
        .ok_or("an unlisted violation must fail")?;
    assert!(
        error.contains("unlisted violations") && error.contains("j: \\\"y\\\" carries a token"),
        "{error}"
    );
    Ok(())
}

#[test]
fn matching_sets_pass_the_shared_verdict() -> TestResult {
    let both = set(&["j: \"z\" carries a token"]);
    exception_verdict(&both, &both, &both)?;
    Ok(())
}
