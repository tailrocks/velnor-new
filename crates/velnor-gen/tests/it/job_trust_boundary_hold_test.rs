// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::{Value, json};
use velnor_gen::expected_files;

use crate::facts::TestResult;
use crate::golden::{load, samples};
use crate::job_trust_boundary::{secret_job_violations, violations};
use crate::job_trust_boundary_credential::{credential_env_violations, write_job_violations};
use crate::job_trust_boundary_location::in_workflow;
use crate::job_trust_boundary_shapes_corpus::{accepted, assert_every_mutant_is_rejected};
use crate::private_sources_handoff::hold::{HOLD, pinned};
use crate::yaml_tree::document;

const PRODUCER: &str = "private-sources";
const SAMPLES: [&str; 2] = ["image-private-handoff", "private-two-roots"];

fn producers() -> Result<Vec<(String, String)>, Box<dyn Error>> {
    let mut found = Vec::new();
    for sample in SAMPLES {
        for (path, text) in expected_files(&pinned(load(&samples().join(sample))?, HOLD)?)? {
            let file = path.as_str().rsplit('/').next().unwrap_or_default();
            if path.as_str().starts_with(".github/workflows/")
                && document(&text)?["jobs"][PRODUCER].is_object()
            {
                found.push((format!("{sample}/{file}"), text));
            }
        }
    }
    Ok(found)
}

fn steps_running(needle: &str) -> Result<Vec<Value>, Box<dyn Error>> {
    let mut found = Vec::new();
    for (id, text) in producers()? {
        let step = document(&text)?["jobs"][PRODUCER]["steps"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|step| step["run"].as_str().is_some_and(|run| run.contains(needle)))
            .cloned()
            .ok_or_else(|| format!("{id}: no step runs {needle}"))?;
        found.push(step);
    }
    Ok(found)
}

#[test]
fn a_producer_with_a_hold_passes_every_job_guard() -> TestResult {
    let producers = producers()?;
    assert_eq!(producers.len(), 3);
    let mut refused = Vec::new();
    for (id, text) in &producers {
        let scans = [violations, secret_job_violations, write_job_violations, credential_env_violations];
        for scan in scans {
            let lines = in_workflow(id, || scan(text))?;
            refused.extend(
                lines
                    .into_iter()
                    .filter(|line| line.contains(PRODUCER))
                    .map(|line| format!("{id}: {line}")),
            );
        }
    }
    assert!(refused.is_empty(), "{refused:#?}");
    for step in [steps_running("sources budget ")?, steps_running("sources hold ")?].concat() {
        assert!(accepted(&step)?, "{step}");
    }
    Ok(())
}

#[test]
fn a_hold_or_budget_step_that_differs_from_the_rendered_one_is_reported() -> TestResult {
    let mut mutants = Vec::new();
    for (command, argument) in [("sources hold ", "--minutes "), ("sources hold ", "--until-job-minute "), ("sources budget ", "--hold-minutes ")] {
        for step in steps_running(command)? {
            let run = step["run"].as_str().ok_or("no run")?;
            let (head, minutes) = run.rsplit_once(argument).ok_or("no minutes")?;
            let tails = ["", "0", "361", "007", "+7", "-7", "7x", "7 ", "7 --more", "$MINUTES", "7; id", "7\nid"];
            for tail in tails {
                let mut mutant = step.clone();
                mutant["run"] = json!(format!("{head}{argument}{tail}"));
                mutants.push((format!("{command}{tail:?}"), mutant));
            }
            for (from, to) in [("VELNOR_SOURCES_RECIPIENTS", "OTHER"), (command, "sources stage "), ("$VELNOR_EXEC", "$OTHER")] {
                let mut mutant = step.clone();
                mutant["run"] = json!(format!("{}{argument}{minutes}", head.replacen(from, to, 1)));
                mutants.push((format!("{command}{to}"), mutant));
            }
            for (key, value) in [("ACTIONS_RUNTIME_TOKEN", "x"), ("VELNOR_SOURCES_SIGNING_KEY", "${{ secrets.K }}")] {
                let mut mutant = step.clone();
                mutant["env"][key] = json!(value);
                mutants.push((format!("{command}{key}"), mutant));
            }
            let mut mutant = step.clone();
            mutant["if"] = json!("${{ always() }}");
            mutants.push((format!("{command}if"), mutant));
        }
    }
    for mut mutant in steps_running("sources hold ")? {
        drop(mutant["env"].as_object_mut().ok_or("no env")?.remove("ACTIONS_RUNTIME_TOKEN"));
        mutant["env"]["ACTIONS_RUNTIME_TOKEN"] = json!("${{ env.ACTIONS_RUNTIME_TOKEN }}");
        mutants.push(("a hold that keeps the token".to_owned(), mutant));
    }
    assert_every_mutant_is_rejected("the hold", &mutants)
}
