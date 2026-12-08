// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::cache_api::{Entry, client, exact_entries};
use crate::cache::encode;
use crate::cli_cache::DeleteEntryArgs;
use crate::error::CiError;
use crate::escape::{escape, inert, shell_quote};
use crate::github::{GitHubWrite, Repo};
use crate::restore_clock::SAFETY_MARGIN_SECONDS;
use crate::time::{parse_utc, utc_text};

const DEFAULT_API: &str = "https://api.github.com";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: u64,
    pub version: String,
    pub reference: String,
}

fn describe(entries: &[&Entry]) -> String {
    entries
        .iter()
        .map(|entry| {
            format!(
                "ID {} version {} on {}",
                entry.id,
                inert(&entry.version),
                inert(&entry.reference)
            )
        })
        .collect::<Vec<_>>()
        .join("; ")
}

fn holders(
    github: &dyn GitHubWrite,
    repo: &Repo,
    key: &str,
    refs: &[String],
) -> Result<Vec<Entry>, CiError> {
    let mut held = Vec::new();
    for reference in refs {
        let path = format!(
            "/repos/{repo}/actions/caches?key={}&ref={}",
            encode(key),
            encode(reference)
        );
        held.extend(
            exact_entries(github, &path)?
                .into_iter()
                .filter(|entry| entry.key == key && entry.reference == *reference),
        );
    }
    Ok(held)
}

#[must_use]
pub fn ref_options(refs: &[String]) -> String {
    refs.iter().fold(String::new(), |mut line, reference| {
        line.push_str(" --ref ");
        line.push_str(&shell_quote(reference));
        line
    })
}

fn rerun_command(repo: &Repo, key: &str, refs: &[String], stamp: &str) -> String {
    format!(
        "velnor-ci cache delete-entry --repo {} --key {}{} --restored-before {}",
        shell_quote(&repo.to_string()),
        shell_quote(key),
        ref_options(refs),
        shell_quote(stamp)
    )
}

fn late_refusal(
    entry: &Entry,
    saved: i64,
    repo: &Repo,
    key: &str,
    refs: &[String],
    stamp: &str,
) -> String {
    let rerun = saved
        .checked_add(1)
        .map(|later| rerun_command(repo, key, refs, &utc_text(later)))
        .map(|command| {
            if escape(&command, false) == command {
                format!("`{command}` (with the GITHUB_API_URL and GITHUB_TOKEN of this run)")
            } else {
                "a command with an explicit --restored-before later than the entry's save time"
                    .to_owned()
            }
        })
        .unwrap_or_else(|| "a command with a valid explicit --restored-before".to_owned());
    format!(
        "the entry ID {} ({}) was saved at {}, which is not before the cutoff {stamp}. The cutoff is the time this run's restore began minus a safety margin of {} minutes, so the entry was saved within {} minutes before this run's restore or after it, and it cannot be shown to be the entry this run read; nothing was deleted. Use this only if you know the entry was saved before this run's restore began: rerun step 1 with an explicit --restored-before later than the save time: {rerun}",
        entry.id,
        inert(key),
        inert(&entry.created_at),
        SAFETY_MARGIN_SECONDS / 60,
        SAFETY_MARGIN_SECONDS / 60
    )
}

fn first_candidate<'a>(
    held: &'a [Entry],
    refs: &[String],
    key: &str,
) -> Result<&'a Entry, CiError> {
    if let Some(entry) = held.iter().find(|entry| entry.version.is_empty()) {
        return Err(CiError::new(format!(
            "the entry ID {} has the key {} but the API reported no version for it, so the entries cannot be told apart; nothing was deleted",
            entry.id,
            inert(key)
        )));
    }
    let Some(first) = held.first() else {
        let searched: Vec<String> = refs.iter().map(|reference| inert(reference)).collect();
        return Err(CiError::new(format!(
            "no cache entry has the key {} on {}; nothing was deleted",
            inert(key),
            searched.join(" or ")
        )));
    };
    if first.reference != refs[0] {
        return Err(later_refusal(first, refs, key));
    }
    let on_first: Vec<&Entry> = held
        .iter()
        .filter(|entry| entry.reference == first.reference)
        .collect();
    if on_first.len() > 1 {
        return Err(CiError::new(format!(
            "{} entries have the key {} on {}; nothing was deleted. Entries found: {}",
            on_first.len(),
            inert(key),
            inert(&first.reference),
            describe(&on_first)
        )));
    }
    let other_versions: Vec<&Entry> = held
        .iter()
        .filter(|entry| entry.version != first.version)
        .collect();
    if !other_versions.is_empty() {
        let all: Vec<&Entry> = held.iter().collect();
        return Err(CiError::new(format!(
            "the key {} is held under more than one version, and the restore may have used any ref that holds it; nothing was deleted. Entries found: {}. Check which version the job used, then delete that entry with --id <ID> --key {}",
            inert(key),
            describe(&all),
            shell_quote(key)
        )));
    }
    Ok(first)
}

fn later_refusal(first: &Entry, refs: &[String], key: &str) -> CiError {
    let earlier: Vec<String> = refs
        .iter()
        .take_while(|reference| **reference != first.reference)
        .map(|reference| inert(reference))
        .collect();
    let checked: Vec<String> = refs.iter().map(|reference| inert(reference)).collect();
    CiError::new(format!(
        "the key {} is no longer on {} (refs checked, in order: {}; the first ref that holds it is {}); if you or another job already deleted this run's entry, stop. Otherwise the restore read {}; re-run with `--ref {}` first only if you know this run restored from it; nothing was deleted",
        inert(key),
        earlier.join(" or "),
        checked.join(", "),
        inert(&first.reference),
        inert(&first.reference),
        shell_quote(&first.reference)
    ))
}

fn check_restore_time(
    entry: &Entry,
    repo: &Repo,
    key: &str,
    refs: &[String],
    restored_before: &str,
) -> Result<(), CiError> {
    let Some(cutoff) = parse_utc(restored_before) else {
        return Err(CiError::new(format!(
            "pass --restored-before as the RFC 3339 UTC time the notice printed, such as 2026-11-22T10:00:00Z; {} is not one; nothing was deleted",
            inert(restored_before)
        )));
    };
    match parse_utc(&entry.created_at) {
        Some(saved) if saved < cutoff => Ok(()),
        Some(saved) => Err(CiError::new(late_refusal(
            entry,
            saved,
            repo,
            key,
            refs,
            restored_before,
        ))),
        None => Err(CiError::new(format!(
            "the entry ID {} ({}) has no usable created_at ({}), so it cannot be shown to predate this run's restore (cutoff {restored_before}); nothing was deleted",
            entry.id,
            inert(key),
            inert(&entry.created_at)
        ))),
    }
}

pub fn resolve_entry(
    github: &dyn GitHubWrite,
    repo: &Repo,
    key: &str,
    refs: &[String],
    restored_before: &str,
) -> Result<Candidate, CiError> {
    if key.is_empty() || refs.is_empty() || refs.iter().any(String::is_empty) {
        return Err(CiError::new("pass the exact cache key and its refs"));
    }
    let held = holders(github, repo, key, refs)?;
    let entry = first_candidate(&held, refs, key)?;
    check_restore_time(entry, repo, key, refs, restored_before)?;
    Ok(Candidate {
        id: entry.id,
        version: entry.version.clone(),
        reference: entry.reference.clone(),
    })
}

pub fn delete_by_id(
    github: &dyn GitHubWrite,
    repo: &Repo,
    key: &str,
    id: u64,
) -> Result<String, CiError> {
    if key.is_empty() {
        return Err(CiError::new("pass the exact cache key and its refs"));
    }
    let named = inert(key);
    let path = format!("/repos/{repo}/actions/caches?key={}", encode(key));
    let entry = exact_entries(github, &path)?
        .into_iter()
        .find(|entry| entry.id == id && entry.key == key);
    let Some(entry) = entry else {
        return Err(CiError::new(format!(
            "no cache entry with ID {id} has the key {named}: it was deleted already or belongs to another key; nothing was deleted"
        )));
    };
    match github.delete(&format!("/repos/{repo}/actions/caches/{}", entry.id)) {
        Ok(()) => {}
        Err(error) if error.is_missing() => {
            return Err(CiError::new(format!(
                "entry {} ({named}) was already gone; nothing was deleted",
                entry.id
            )));
        }
        Err(error) => return Err(error),
    }
    Ok(format!(
        "deleted cache entry ID {} ({named}, version {}, {})\n",
        entry.id,
        inert(&entry.version),
        inert(&entry.reference)
    ))
}

#[must_use]
pub fn resolved_report(repo: &Repo, key: &str, found: &Candidate, api_url: &str) -> String {
    let named = inert(key);
    let api_prefix = if api_url == DEFAULT_API {
        String::new()
    } else {
        format!("GITHUB_API_URL={} ", shell_quote(api_url))
    };
    format!(
        "cache entry ID {} ({named}, version {}, {}) is the entry on the first --ref, the ref the restore reads first; nothing was deleted\nThe two steps are needed once per run, not once per job: when another job of this run already deleted its entry, step 1 refuses instead of naming a later ref's entry. To delete exactly this entry, run the same command with the refs and --restored-before replaced by its ID, with GITHUB_TOKEN taken from the same source as for this command (a token is never printed): {api_prefix}velnor-ci cache delete-entry --repo {} --key {} --id {}\n",
        found.id,
        inert(&found.version),
        inert(&found.reference),
        shell_quote(&repo.to_string()),
        shell_quote(key),
        found.id
    )
}

pub(super) fn run(args: &DeleteEntryArgs) -> Result<String, CiError> {
    let (github, repo) = client(args.repo.as_deref())?;
    if let Some(id) = args.id {
        return delete_by_id(&github, &repo, &args.key, id);
    }
    let restored_before = args.restored_before.as_deref().unwrap_or_default();
    let found = resolve_entry(&github, &repo, &args.key, &args.refs, restored_before)?;
    Ok(resolved_report(&repo, &args.key, &found, &super::api_url()))
}
