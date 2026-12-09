// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde_json::{Map, Value, json};

use crate::facts::TestResult;
use crate::trust_configs::built;
use crate::trust_mutants::{Seg, accepted_report, keys, mutants};
use crate::trust_window::{INHERITED, reads_secret, snapshot_of, steps, verdict, window_end};

fn minting_only(tree: &Value) -> Value {
    let snapshot = snapshot_of(tree);
    let jobs: Map<String, Value> = tree["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(id, _)| snapshot["jobs"].get(id.as_str()).is_some())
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

fn window_roots(tree: &Value, id: &str, end: usize) -> Vec<Vec<Seg>> {
    let mut roots: Vec<Vec<Seg>> = tree["jobs"][id]
        .as_object()
        .into_iter()
        .flat_map(|job| job.keys())
        .filter(|key| key.as_str() != "steps")
        .map(|key| path(&["jobs", id, key], None))
        .collect();
    roots.extend((0..=end).map(|index| path(&["jobs", id, "steps"], Some(index))));
    roots.extend(INHERITED.iter().filter(|key| !tree[**key].is_null()).map(|key| path(&[key], None)));
    roots
}

fn extra_mutants(tree: &Value, id: &str, end: usize) -> Vec<(String, Value)> {
    let mut found = Vec::new();
    for index in 0..=end {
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
fn every_single_value_change_in_a_token_window_is_refused() -> TestResult {
    let mut total = 0;
    let mut accepted = Vec::new();
    for (config, tree) in built()? {
        let tree = minting_only(&tree);
        assert!(snapshot_of(&tree)["jobs"].as_object().is_some_and(|jobs| !jobs.is_empty()), "{config}");
        verdict(&config, &tree)?;
        for id in tree["jobs"].as_object().into_iter().flat_map(|jobs| jobs.keys()) {
            let end = window_end(&tree["jobs"][id]).ok_or("a minting job has no window")?;
            let mut all = mutants(&tree, &window_roots(&tree, id, end));
            all.extend(extra_mutants(&tree, id, end));
            assert!(all.len() > 20, "{config} {id}: {}", all.len());
            total += all.len();
            accepted.extend(
                all.into_iter()
                    .filter(|(_, mutant)| verdict(&config, mutant).is_ok())
                    .map(|(name, _)| format!("{config} {id} {name}")),
            );
        }
    }
    assert!(accepted.is_empty(), "{}", accepted_report(total, &accepted, "window mutations"));
    Ok(())
}

#[test]
fn a_change_to_a_step_after_the_window_is_accepted() -> TestResult {
    let mut total = 0;
    let mut refused = Vec::new();
    for (config, tree) in built()? {
        let tree = minting_only(&tree);
        for id in tree["jobs"].as_object().into_iter().flat_map(|jobs| jobs.keys()) {
            let job = &tree["jobs"][id];
            let end = window_end(job).ok_or("a minting job has no window")?;
            let list = steps(job);
            let quiet = |index: usize| list.get(index).is_none_or(|step| !reads_secret(step));
            let roots: Vec<Vec<Seg>> = (end + 1..list.len())
                .filter(|index| quiet(*index) && quiet(index + 1))
                .map(|index| path(&["jobs", id, "steps"], Some(index)))
                .collect();
            let all = mutants(&tree, &roots);
            total += all.len();
            refused.extend(
                all.into_iter()
                    .filter(|(_, mutant)| verdict(&config, mutant).is_err())
                    .map(|(name, _)| format!("{config} {id} {name}")),
            );
        }
    }
    assert!(total > 20, "{total}");
    assert!(refused.is_empty(), "{}", accepted_report(total, &refused, "changes after the window (refused, not accepted)"));
    Ok(())
}
