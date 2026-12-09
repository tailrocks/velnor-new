// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::error::Error;
use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::trust_scan::{Context, Ref, refs_of};

pub(crate) const CHECKOUT: &str = "actions/checkout";
pub(crate) const SNAPSHOT_DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/it/trust_snapshots");
const APP_TOKEN: &str = "actions/create-github-app-token";
const LAUNCHERS: [&str; 2] = [". \"$VELNOR_EXEC\"", "velnor-ci"];
pub(crate) const INHERITED: [&str; 3] = ["env", "defaults", "permissions"];

pub(crate) fn jobs(workflow: &Value) -> Result<&Map<String, Value>, Box<dyn Error>> {
    Ok(workflow["jobs"].as_object().ok_or("no jobs")?)
}

pub(crate) fn steps(job: &Value) -> &[Value] {
    job["steps"].as_array().map_or(&[], Vec::as_slice)
}

pub(crate) fn uses(step: &Value, action: &str) -> bool {
    step["uses"].as_str().is_some_and(|used| used.starts_with(action))
}

pub(crate) fn mints(step: &Value) -> bool {
    let app_action = step["uses"].as_str().and_then(|used| used.split('@').next()) == Some(APP_TOKEN);
    let helper = step["run"].as_str().is_some_and(|run| {
        LAUNCHERS.iter().any(|launcher| {
            run.strip_prefix(launcher)
                .is_some_and(|rest| rest.split_whitespace().next() == Some("app-token"))
        })
    });
    app_action || helper
}

pub(crate) fn reads_secret(value: &Value) -> bool {
    refs_of(value).iter().any(|found| matches!(found, Ref::Named(Context::Secrets, _) | Ref::Whole(Context::Secrets)))
}

fn mint_ids(job: &Value) -> BTreeSet<String> {
    steps(job)
        .iter()
        .filter(|step| mints(step))
        .filter_map(|step| step["id"].as_str().map(str::to_ascii_lowercase))
        .collect()
}

pub(crate) fn window_end(job: &Value) -> Option<usize> {
    let ids = mint_ids(job);
    steps(job).iter().rposition(|step| {
        mints(step)
            || refs_of(step)
                .iter()
                .any(|found| matches!(found, Ref::Named(Context::Steps, id) if ids.contains(id)))
    })
}

fn label(index: usize, step: &Value) -> String {
    let name = step["id"].as_str().or_else(|| step["name"].as_str());
    format!("{index} {}", name.unwrap_or("-"))
}

fn secret_names(value: &Value) -> BTreeSet<String> {
    refs_of(value)
        .into_iter()
        .filter_map(|found| match found {
            Ref::Named(Context::Secrets, name) => Some(name),
            _ => None,
        })
        .collect()
}

fn job_snapshot(job: &Value) -> Option<Value> {
    let end = window_end(job)?;
    let mut meta = job.clone();
    meta.as_object_mut()?.remove("steps");
    let outside: Vec<String> = steps(job)
        .iter()
        .enumerate()
        .skip(end + 1)
        .flat_map(|(index, step)| {
            secret_names(step).into_iter().map(move |name| format!("{} {name}", label(index, step)))
        })
        .collect();
    Some(json!({"job": meta, "window": steps(job)[..=end], "outside_secrets": outside}))
}

pub(crate) fn snapshot_of(tree: &Value) -> Value {
    let minting: Map<String, Value> = tree["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, job)| Some((id.clone(), job_snapshot(job)?)))
        .collect();
    let inherited: Map<String, Value> = INHERITED
        .iter()
        .filter(|key| !tree[**key].is_null())
        .map(|key| ((*key).to_owned(), tree[*key].clone()))
        .collect();
    json!({"jobs": minting, "workflow": inherited})
}

fn structural(tree: &Value) -> Vec<String> {
    let all_jobs: Vec<(&String, &Value)> = tree["jobs"].as_object().into_iter().flatten().collect();
    let mint_secrets: BTreeSet<String> = all_jobs
        .iter()
        .flat_map(|(_, job)| steps(job).iter().filter(|step| mints(step)).flat_map(secret_names))
        .collect();
    let mut problems = Vec::new();
    for (id, job) in all_jobs {
        let minting = steps(job).iter().any(mints);
        let mut meta = job.clone();
        if let Some(map) = meta.as_object_mut() {
            map.remove("steps");
        }
        let parts = std::iter::once(("the job".to_owned(), &meta, false)).chain(
            steps(job).iter().enumerate().map(|(index, step)| (format!("step {}", label(index, step)), step, mints(step))),
        );
        for (place, part, is_mint) in parts {
            for found in refs_of(part) {
                match found {
                    Ref::Whole(Context::Secrets) => problems.push(format!("{id}: {place} reads the whole secrets context")),
                    Ref::Whole(Context::Steps) if minting => problems.push(format!("{id}: {place} reads the whole steps context")),
                    Ref::Named(Context::Secrets, name) if !is_mint && mint_secrets.contains(&name) => {
                        problems.push(format!("{id}: {place} reads the mint secret {name} outside a mint"));
                    }
                    _ => {}
                }
            }
        }
    }
    problems
}

fn differences(committed: &Value, rendered: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    let empty = Map::new();
    let have = rendered["jobs"].as_object().unwrap_or(&empty);
    let want = committed["jobs"].as_object().unwrap_or(&empty);
    for id in have.keys().chain(want.keys()).collect::<BTreeSet<_>>() {
        match (want.get(id), have.get(id)) {
            (None, _) => problems.push(format!("job {id} mints and has no committed snapshot")),
            (_, None) => problems.push(format!("job {id} has a committed snapshot and no longer mints")),
            (Some(want), Some(have)) if want != have => {
                for part in ["job", "window", "outside_secrets"] {
                    if want[part] != have[part] {
                        problems.push(format!("job {id}: {part} differs from the committed snapshot"));
                    }
                }
            }
            _ => {}
        }
    }
    if committed["workflow"] != rendered["workflow"] {
        problems.push("the inherited workflow env, defaults or permissions differ from the committed snapshot".into());
    }
    problems
}

pub(crate) fn verdict_in(dir: &Path, config: &str, tree: &Value) -> Result<(), String> {
    let file = dir.join(format!("{config}.json"));
    let text = fs::read_to_string(&file).map_err(|error| format!("trust snapshot {}: {error}", file.display()))?;
    let committed: Value = serde_json::from_str(&text).map_err(|error| format!("trust snapshot {}: {error}", file.display()))?;
    let mut problems = structural(tree);
    problems.extend(differences(&committed, &snapshot_of(tree)));
    if problems.is_empty() { Ok(()) } else { Err(format!("{config}: {}", problems.join("; "))) }
}

pub(crate) fn verdict(config: &str, tree: &Value) -> Result<(), String> {
    verdict_in(Path::new(SNAPSHOT_DIR), config, tree)
}
