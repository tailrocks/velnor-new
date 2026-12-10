// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::delta_trim::{Entry, Identity, decode, list_caches, older_per_lane};
use crate::error::CiError;
use crate::github::{GitHubWrite, Repo};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Side {
    repo: Option<Identity>,
}
#[derive(Deserialize)]
struct Pull {
    state: String,
    base: Side,
    head: Side,
}

pub fn sweep_deltas(
    github: &dyn GitHubWrite,
    repo: &Repo,
    pull: Option<u64>,
) -> Result<String, CiError> {
    let identity: Identity = decode(&github.get(&format!("/repos/{repo}"))?)?;
    let mut by_pull: BTreeMap<u64, Vec<Entry>> = BTreeMap::new();
    for entry in list_caches(github, repo, &listing_query(pull))? {
        if let Some(number) = pull_of(&entry) {
            by_pull.entry(number).or_default().push(entry);
        }
    }
    let mut doomed = Vec::new();
    let mut swept = 0;
    for (number, entries) in &by_pull {
        let pull: Pull = decode(&github.get(&format!("/repos/{repo}/pulls/{number}"))?)?;
        let same_repo = [&pull.base, &pull.head]
            .iter()
            .all(|side| side.repo.as_ref().is_some_and(|r| r.id == identity.id));
        if !same_repo {
            continue;
        }
        swept += 1;
        match pull.state.as_str() {
            "closed" => doomed.extend(entries.iter().map(|entry| entry.id)),
            "open" => doomed.extend(older_per_lane(entries, &format!("velnor-dlt-pr{number}-"))?),
            other => return Err(CiError::new(format!("unknown pull request state {other}"))),
        }
    }
    for id in &doomed {
        github.delete(&format!("/repos/{repo}/actions/caches/{id}"))?;
    }
    Ok(format!(
        "swept {} pull requests, deleted {} delta entries\n",
        swept,
        doomed.len()
    ))
}

fn pull_of(entry: &Entry) -> Option<u64> {
    let number: u64 = entry
        .r#ref
        .strip_prefix("refs/pull/")?
        .strip_suffix("/merge")?
        .parse()
        .ok()?;
    let rest = entry.key.strip_prefix(&format!("velnor-dlt-pr{number}-"))?;
    (number != 0 && !rest.is_empty()).then_some(number)
}

fn listing_query(pull: Option<u64>) -> String {
    match pull {
        Some(number) => format!("key=velnor-dlt-pr{number}-"),
        None => "key=velnor-dlt-pr".to_owned(),
    }
}
