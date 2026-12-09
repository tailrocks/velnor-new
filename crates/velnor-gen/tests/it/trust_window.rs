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
pub(crate) const INHERITED: [&str; 4] = ["concurrency", "defaults", "env", "permissions"];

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

pub(crate) fn inherits(job: &Value) -> bool {
    job["secrets"].as_str().is_some_and(|secrets| secrets.trim().eq_ignore_ascii_case("inherit"))
}

pub(crate) fn holds_secret(job: &Value) -> bool {
    inherits(job) || reads_secret(job) || steps(job).iter().any(mints)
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

pub(crate) fn mint_secrets(tree: &Value) -> BTreeSet<String> {
    tree["jobs"]
        .as_object()
        .into_iter()
        .flatten()
        .flat_map(|(_, job)| steps(job).iter().filter(|step| mints(step)).flat_map(secret_names))
        .collect()
}

fn job_snapshot(job: &Value) -> Option<Value> {
    if !holds_secret(job) {
        return None;
    }
    let mut meta = job.clone();
    meta.as_object_mut()?.remove("steps");
    Some(json!({"job": meta, "steps": steps(job)}))
}

pub(crate) fn snapshot_of(tree: &Value) -> Value {
    let holding: Map<String, Value> = tree["jobs"]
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
    json!({"jobs": holding, "mint_secrets": mint_secrets(tree), "workflow": inherited})
}

pub(crate) fn refusals(tree: &Value, known: &BTreeSet<String>) -> Vec<String> {
    let names: BTreeSet<String> = known.union(&mint_secrets(tree)).cloned().collect();
    let mut problems = Vec::new();
    for (id, job) in tree["jobs"].as_object().into_iter().flatten() {
        if !names.is_empty() && inherits(job) {
            problems.push(format!("{id}: the job inherits every secret in a tree that holds the mint key"));
        }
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
                    Ref::Named(Context::Secrets, name) if !is_mint && names.contains(&name) => {
                        problems.push(format!("{id}: {place} reads the mint secret {name} outside a mint"));
                    }
                    _ => {}
                }
            }
        }
    }
    problems
}

pub(crate) fn token_exposures(tree: &Value) -> Vec<String> {
    let mut problems = Vec::new();
    for (id, job) in tree["jobs"].as_object().into_iter().flatten() {
        if !steps(job).iter().any(mints) {
            continue;
        }
        for (index, step) in steps(job).iter().enumerate() {
            if refs_of(step).contains(&Ref::Whole(Context::Steps)) {
                problems.push(format!("{id}: step {} reads the whole steps context", label(index, step)));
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
            (None, _) => problems.push(format!("job {id} holds a secret and has no committed snapshot")),
            (_, None) => problems.push(format!("job {id} has a committed snapshot and holds no secret")),
            (Some(want), Some(have)) if want != have => {
                for part in ["job", "steps"] {
                    if want[part] != have[part] {
                        problems.push(format!("job {id}: {part} differ from the committed snapshot"));
                    }
                }
            }
            _ => {}
        }
    }
    if committed["mint_secrets"] != rendered["mint_secrets"] {
        problems.push("the mint secrets differ from the committed snapshot".into());
    }
    if committed["workflow"] != rendered["workflow"] {
        problems.push("the inherited workflow keys differ from the committed snapshot".into());
    }
    problems
}

pub(crate) fn registry(dir: &Path) -> Result<BTreeSet<String>, String> {
    let mut known = BTreeSet::new();
    let entries = fs::read_dir(dir).map_err(|error| format!("trust snapshots {}: {error}", dir.display()))?;
    for entry in entries {
        let path = entry.map_err(|error| error.to_string())?.path();
        if path.extension().is_none_or(|extension| extension != "json") {
            continue;
        }
        let text = fs::read_to_string(&path).map_err(|error| format!("trust snapshot {}: {error}", path.display()))?;
        let snapshot: Value = serde_json::from_str(&text).map_err(|error| format!("trust snapshot {}: {error}", path.display()))?;
        known.extend(snapshot["mint_secrets"].as_array().into_iter().flatten().filter_map(|name| name.as_str().map(str::to_owned)));
    }
    Ok(known)
}

pub(crate) struct Committed {
    snapshot: Value,
    known: BTreeSet<String>,
}

pub(crate) fn load(dir: &Path, config: &str) -> Result<Committed, String> {
    let file = dir.join(format!("{config}.json"));
    let text = fs::read_to_string(&file).map_err(|error| format!("trust snapshot {}: {error}", file.display()))?;
    let snapshot = serde_json::from_str(&text).map_err(|error| format!("trust snapshot {}: {error}", file.display()))?;
    Ok(Committed { snapshot, known: registry(dir)? })
}

pub(crate) fn judge(config: &str, committed: &Committed, tree: &Value) -> Result<(), String> {
    let mut problems = refusals(tree, &committed.known);
    problems.extend(token_exposures(tree));
    problems.extend(differences(&committed.snapshot, &snapshot_of(tree)));
    if problems.is_empty() { Ok(()) } else { Err(format!("{config}: {}", problems.join("; "))) }
}

pub(crate) fn verdict_in(dir: &Path, config: &str, tree: &Value) -> Result<(), String> {
    judge(config, &load(dir, config)?, tree)
}

pub(crate) fn verdict(config: &str, tree: &Value) -> Result<(), String> {
    verdict_in(Path::new(SNAPSHOT_DIR), config, tree)
}
