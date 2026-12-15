// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::facts::TestResult;
use crate::trust_configs::built;
use crate::trust_mutants::{Seg, accepted_report, keys, mutants, refused_report};
use crate::io_trust_window::{INHERITED, SNAPSHOT_DIR, holds_secret, judge, load, snapshot_of, steps};

fn holders_only(tree: &Value) -> Value {
    let jobs: Map<String, Value> = tree["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(_, job)| holds_secret(job))
        .map(|(id, job)| (id.clone(), job.clone()))
        .collect();
    let mut pruned = json!({"jobs": jobs});
    for key in INHERITED {
        if !tree[key].is_null() {
            pruned[key] = tree[key].clone();
        }
    }
    pruned
}

fn path(parts: &[&str], index: Option<usize>) -> Vec<Seg> {
    let mut found = keys(parts);
    found.extend(index.map(Seg::Idx));
    found
}

fn sampled(tree: &Value, roots: &[Vec<Seg>], per_root: usize) -> Vec<(String, Value)> {
    roots
        .iter()
        .flat_map(|root| {
            let all = mutants(tree, std::slice::from_ref(root));
            let stride = all.len().div_ceil(per_root).max(1);
            all.into_iter().step_by(stride)
        })
        .collect()
}

fn job_roots(tree: &Value, id: &str) -> Vec<Vec<Seg>> {
    let mut roots: Vec<Vec<Seg>> = tree["jobs"][id]
        .as_object()
        .into_iter()
        .flat_map(|job| job.keys())
        .filter(|key| key.as_str() != "steps")
        .map(|key| path(&["jobs", id, key], None))
        .collect();
    roots.extend((0..steps(&tree["jobs"][id]).len()).map(|index| path(&["jobs", id, "steps"], Some(index))));
    roots.extend(INHERITED.iter().filter(|key| !tree[**key].is_null()).map(|key| path(&[key], None)));
    roots
}

fn extra_mutants(tree: &Value, id: &str) -> Vec<(String, Value)> {
    let mut found = Vec::new();
    for index in 0..=steps(&tree["jobs"][id]).len() {
        let mut next = tree.clone();
        if let Some(list) = next["jobs"][id]["steps"].as_array_mut() {
            list.insert(index, json!({"name": "Untrusted", "run": "make"}));
            found.push((format!("insert a step at {index}"), next));
        }
    }
    let mut next = tree.clone();
    next["jobs"][id]["mutant"] = json!("1");
    found.push(("add a job key".to_owned(), next));
    for key in INHERITED.iter().filter(|key| tree[**key].is_null()) {
        let mut next = tree.clone();
        next[*key] = json!({"mutant": "1"});
        found.push((format!("add the workflow {key}"), next));
    }
    found
}

#[test]
fn every_single_value_change_in_a_secret_holding_job_is_refused() -> TestResult {
    let mut total = 0;
    let mut accepted = Vec::new();
    for (config, tree) in built()? {
        let tree = holders_only(&tree);
        assert!(snapshot_of(&tree)["jobs"].as_object().is_some_and(|jobs| !jobs.is_empty()), "{config}");
        let committed = load(Path::new(SNAPSHOT_DIR), &config)?;
        judge(&config, &committed, &tree)?;
        for id in tree["jobs"].as_object().into_iter().flat_map(|jobs| jobs.keys()) {
            let mut all = sampled(&tree, &job_roots(&tree, id), 2);
            all.extend(extra_mutants(&tree, id));
            assert!(all.len() > 20, "{config} {id}: {}", all.len());
            total += all.len();
            accepted.extend(
                all.into_iter()
                    .filter(|(_, mutant)| judge(&config, &committed, mutant).is_ok())
                    .map(|(name, _)| format!("{config} {id} {name}")),
            );
        }
    }
    assert!(accepted.is_empty(), "{}", accepted_report(total, &accepted, "secret-holding job mutations"));
    Ok(())
}

#[test]
fn a_change_to_a_job_that_holds_no_secret_is_not_a_snapshot_diff() -> TestResult {
    let mut total = 0;
    let mut refused = Vec::new();
    for (config, tree) in built()? {
        let committed = load(Path::new(SNAPSHOT_DIR), &config)?;
        for id in tree["jobs"].as_object().into_iter().flatten().filter(|(_, job)| !holds_secret(job)).map(|(id, _)| id) {
            let count = steps(&tree["jobs"][id]).len();
            let roots: Vec<Vec<Seg>> = (0..count).step_by(count / 4 + 1).map(|index| path(&["jobs", id, "steps"], Some(index))).collect();
            let all = sampled(&tree, &roots, 2);
            total += all.len();
            refused.extend(
                all.into_iter()
                    .filter(|(_, mutant)| judge(&config, &committed, mutant).is_err())
                    .map(|(name, _)| format!("{config} {id} {name}")),
            );
        }
    }
    assert!(total > 20, "{total}");
    assert!(refused.is_empty(), "{}", refused_report(total, &refused, "changes to jobs without a secret"));
    Ok(())
}
