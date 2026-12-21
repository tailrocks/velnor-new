// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::error::Error;

use serde_json::Value as Json;
use velnor_model::{JobId, RepoPath, VerdictSpec};
use velnor_rust::{Need, Verdict, decide};

use crate::facts::TestResult;
use crate::pipeline::workflow;
use crate::pr_ci_sim::{Event, fork_pull, other, pull, simulate_planned, state, strings};
use crate::private_base_caches::GIT_LOCK;
use crate::private_sources::private_repo;
use crate::private_sources_handoff::HANDOFF_SECTION;
use crate::yaml_tree::document;

const PRODUCER: &str = "private-sources";
const ROOTS: [&str; 2] = ["Cargo.toml", "tools/a/Cargo.toml"];
const NEEDED: &str = "private-sources was scheduled by the plan and its result is skipped";

struct Generated {
    tree: Json,
    spec: VerdictSpec,
    modes: Vec<String>,
}

fn generated(helper: &str) -> Result<Generated, Box<dyn Error>> {
    let mut repo = private_repo(&ROOTS, HANDOFF_SECTION, helper)?;
    for root in ROOTS {
        let lock = RepoPath::new(root)?.sibling(&RepoPath::new("Cargo.lock")?);
        repo.files.insert(lock, GIT_LOCK.as_bytes().to_vec());
    }
    let tree = document(&workflow(&repo)?)?;
    let spec = tree
        .pointer("/jobs/required/steps")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .find_map(|step| step.pointer("/env/GATE_SPEC").and_then(Json::as_str))
        .ok_or("no gate spec")?;
    let spec = VerdictSpec::from_text(spec)?;
    let producer = tree
        .pointer(&format!("/jobs/{PRODUCER}/if"))
        .and_then(Json::as_str)
        .ok_or("no producer condition")?;
    let modes: Vec<String> = plan_outputs(&tree)?
        .into_iter()
        .filter(|key| producer.contains(&format!(".outputs.{key} ")))
        .collect();
    assert_eq!(modes.len(), ROOTS.len(), "{producer}");
    Ok(Generated { tree, spec, modes })
}

fn plan_outputs(tree: &Json) -> Result<Vec<String>, Box<dyn Error>> {
    Ok(tree
        .pointer("/jobs/rust-plan/outputs")
        .and_then(Json::as_object)
        .ok_or("no plan outputs")?
        .keys()
        .cloned()
        .collect())
}

impl Generated {
    fn outputs(&self, selected: &[String]) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
        Ok(plan_outputs(&self.tree)?
            .into_iter()
            .map(|key| {
                let value = if selected.contains(&key) {
                    "some"
                } else if key.ends_with("_mode") {
                    "none"
                } else {
                    "skip"
                };
                (key, value.to_owned())
            })
            .collect())
    }

    fn run(
        &self,
        event: &Event,
        selected: &[String],
    ) -> Result<BTreeMap<String, String>, Box<dyn Error>> {
        simulate_planned(&self.tree, event, &self.outputs(selected)?)
    }

    fn judge(
        &self,
        event: &Event,
        selected: &[String],
        results: &BTreeMap<String, String>,
    ) -> Result<Verdict, Box<dyn Error>> {
        let outputs = self.outputs(selected)?;
        let mut needs = BTreeMap::new();
        for job in strings(self.tree.pointer("/jobs/required/needs")) {
            let id = JobId::new(&job)?;
            let need = Need {
                result: results.get(&job).cloned(),
                outputs: if id == self.spec.plan {
                    outputs.clone()
                } else {
                    BTreeMap::new()
                },
            };
            needs.insert(id, need);
        }
        Ok(decide(&self.spec, &needs, Some(event.name)))
    }
}

#[test]
fn a_plan_that_needs_no_private_sources_passes_with_that_job_skipped() -> TestResult {
    let generated = generated("0.1.139")?;
    for event in [pull(false, &[]), other("push", "refs/heads/main")] {
        let results = generated.run(&event, &[])?;
        assert_eq!(state(&results, PRODUCER), "skipped", "{results:?}");
        let verdict = generated.judge(&event, &[], &results)?;
        assert!(verdict.passed, "{}", verdict.table());
    }
    Ok(())
}

#[test]
fn every_selection_that_runs_the_producer_passes() -> TestResult {
    let generated = generated("0.1.139")?;
    let event = pull(false, &[]);
    let selections = [
        generated.modes.clone(),
        generated.modes[..1].to_vec(),
        generated.modes[1..].to_vec(),
    ];
    for selected in selections {
        let results = generated.run(&event, &selected)?;
        assert_eq!(state(&results, PRODUCER), "success", "{selected:?}");
        let verdict = generated.judge(&event, &selected, &results)?;
        assert!(verdict.passed, "{selected:?}\n{}", verdict.table());
    }
    Ok(())
}

#[test]
fn a_skipped_producer_that_a_planned_job_needs_fails() -> TestResult {
    let generated = generated("0.1.139")?;
    let event = pull(false, &[]);
    for mode in &generated.modes {
        let selected = std::slice::from_ref(mode);
        let mut results = generated.run(&event, selected)?;
        results.insert(PRODUCER.to_owned(), "skipped".to_owned());
        let verdict = generated.judge(&event, selected, &results)?;
        assert!(!verdict.passed, "{mode}\n{}", verdict.table());
        assert!(
            verdict.problems.iter().any(|problem| problem == NEEDED),
            "{mode}: {:?}",
            verdict.problems
        );
    }
    let fork = fork_pull(&[]);
    let results = generated.run(&fork, &generated.modes)?;
    assert_eq!(state(&results, PRODUCER), "skipped", "{results:?}");
    let verdict = generated.judge(&fork, &generated.modes, &results)?;
    assert!(
        verdict.problems.iter().any(|problem| problem == NEEDED),
        "{:?}",
        verdict.problems
    );
    Ok(())
}

#[test]
fn a_helper_that_cannot_read_the_consumers_gets_the_older_spec() -> TestResult {
    let older = generated("0.1.138")?;
    assert!(!older.spec.text().contains("needed-by:"));
    assert!(older.spec.text().contains("--job private-sources=always "));
    Ok(())
}
