// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::delta_trim::{Entry, Identity, decode, older_per_lane};
use crate::error::CiError;
use crate::github::{GitHubWrite, Repo};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

const PAGE: usize = 100;

#[derive(Deserialize)]
struct Side {
    repo: Option<Identity>,
}
#[derive(Deserialize)]
struct Pull {
    number: u64,
    state: String,
    base: Side,
    head: Side,
}
#[derive(Deserialize)]
struct CachePage {
    actions_caches: Vec<Entry>,
}

#[derive(Default)]
struct Outcome {
    deleted: usize,
    failures: Vec<CiError>,
}

impl Outcome {
    fn delete_all(&mut self, github: &dyn GitHubWrite, repo: &Repo, ids: Vec<u64>) {
        for id in ids {
            match github.delete(&format!("/repos/{repo}/actions/caches/{id}")) {
                Ok(()) => self.deleted += 1,
                Err(error) if error.is_missing() => {}
                Err(error) => {
                    self.failures.push(error);
                    return;
                }
            }
        }
    }

    fn finish(&self, swept: usize) -> Result<String, CiError> {
        let summary = format!(
            "swept {swept} pull requests, deleted {} delta entries",
            self.deleted
        );
        match self.failures.first() {
            None => Ok(format!("{summary}\n")),
            Some(first) => Err(CiError::new(format!(
                "{summary}, {} failed; first: {first}",
                self.failures.len()
            ))),
        }
    }
}

#[derive(Clone, Copy)]
enum Standing {
    Closed,
    Own,
    Other,
}

impl Pull {
    fn same_repository(&self, identity: &Identity) -> bool {
        [&self.base, &self.head]
            .iter()
            .all(|side| side.repo.as_ref().is_some_and(|r| r.id == identity.id))
    }

    fn standing(&self, identity: &Identity) -> Standing {
        match self.state.as_str() {
            "closed" => Standing::Closed,
            "open" if self.same_repository(identity) => Standing::Own,
            _ => Standing::Other,
        }
    }
}

pub fn sweep_deltas(
    github: &dyn GitHubWrite,
    repo: &Repo,
    pull: Option<u64>,
) -> Result<String, CiError> {
    let identity: Identity = decode(&github.get(&format!("/repos/{repo}"))?)?;
    let mut by_pull: BTreeMap<u64, Vec<Entry>> = BTreeMap::new();
    for entry in list_entries(github, repo, &listing_query(pull))? {
        if let Some(number) = pull_of(&entry) {
            by_pull.entry(number).or_default().push(entry);
        }
    }
    let listed = if by_pull.is_empty() || pull.is_some() {
        BTreeMap::new()
    } else {
        open_pulls(github, repo, &identity)?
    };
    let mut outcome = Outcome::default();
    for (number, entries) in &by_pull {
        let standing = match listed.get(number) {
            Some(standing) => Ok(*standing),
            None => lookup(github, repo, *number).map(|found| found.standing(&identity)),
        };
        let doomed: Vec<u64> = match standing {
            Ok(Standing::Closed) => entries.iter().map(|entry| entry.id).collect(),
            Ok(Standing::Own) => older_per_lane(entries, &format!("velnor-dlt-pr{number}-"))
                .unwrap_or_else(|error| {
                    outcome.failures.push(error);
                    Vec::new()
                }),
            Ok(Standing::Other) => Vec::new(),
            Err(error) => {
                outcome.failures.push(error);
                Vec::new()
            }
        };
        outcome.delete_all(github, repo, doomed);
    }
    outcome.finish(by_pull.len())
}

fn lookup(github: &dyn GitHubWrite, repo: &Repo, number: u64) -> Result<Pull, CiError> {
    decode(&github.get(&format!("/repos/{repo}/pulls/{number}"))?)
}

fn open_pulls(
    github: &dyn GitHubWrite,
    repo: &Repo,
    identity: &Identity,
) -> Result<BTreeMap<u64, Standing>, CiError> {
    let mut open = BTreeMap::new();
    let mut seen = BTreeSet::new();
    for page in 1.. {
        let pulls: Vec<Pull> = decode(&github.get(&format!(
            "/repos/{repo}/pulls?state=open&per_page={PAGE}&page={page}"
        ))?)?;
        let count = pulls.len();
        let mut fresh = false;
        for found in pulls {
            fresh |= seen.insert(found.number);
            open.insert(found.number, found.standing(identity));
        }
        if count < PAGE || !fresh {
            break;
        }
    }
    Ok(open)
}

fn list_entries(github: &dyn GitHubWrite, repo: &Repo, query: &str) -> Result<Vec<Entry>, CiError> {
    let mut entries = Vec::new();
    let mut seen = BTreeSet::new();
    for page in 1.. {
        let listing: CachePage = decode(&github.get(&format!(
            "/repos/{repo}/actions/caches?{query}&per_page={PAGE}&page={page}"
        ))?)?;
        let count = listing.actions_caches.len();
        let before = seen.len();
        for entry in listing.actions_caches {
            if seen.insert(entry.id) {
                entries.push(entry);
            }
        }
        if count < PAGE || seen.len() == before {
            break;
        }
    }
    Ok(entries)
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
