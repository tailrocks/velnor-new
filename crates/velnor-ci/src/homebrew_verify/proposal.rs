// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_release::FormulaName;

use super::change::{Change, ChangeKind};
use super::error::{HomebrewVerifyError, ItemKind};
use super::tree::{EntryKind, Tree};

const FORMULA_PROPOSAL_PREFIX: &str = "velnor/formula/";
const CASK_PROPOSAL_PREFIX: &str = "velnor/cask/";

#[derive(Deserialize)]
struct Event {
    pull_request: PullRequest,
}

#[derive(Deserialize)]
struct PullRequest {
    head: Head,
    base: Commit,
}

#[derive(Deserialize)]
struct Head {
    #[serde(rename = "ref")]
    name: String,
    repo: Option<HeadRepo>,
    sha: String,
}

#[derive(Deserialize)]
struct Commit {
    sha: String,
}

#[derive(Debug, PartialEq, Eq)]
pub struct PullRequestEvent {
    pub head_ref: Option<String>,
    pub base_sha: String,
    pub head_sha: String,
}

fn valid_event_sha(sha: &str) -> bool {
    sha.len() == 40
        && sha
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit() && !byte.is_ascii_uppercase())
}

#[derive(Deserialize)]
struct HeadRepo {
    full_name: String,
}

pub fn same_repository_head(
    event: &str,
    repository: &str,
) -> Result<Option<PullRequestEvent>, HomebrewVerifyError> {
    let event: Event = serde_json::from_str(event).map_err(|_| {
        HomebrewVerifyError::Malformed(
            "GITHUB_EVENT_PATH is not a pull request event with base.sha and head.sha".to_owned(),
        )
    })?;
    let request = event.pull_request;
    for (name, sha) in [
        ("base.sha", &request.base.sha),
        ("head.sha", &request.head.sha),
    ] {
        if !valid_event_sha(sha) {
            return Err(HomebrewVerifyError::Malformed(format!(
                "pull request event has malformed {name}"
            )));
        }
    }
    let PullRequest { head, base } = request;
    let same_repository = head
        .repo
        .as_ref()
        .is_some_and(|repo| repo.full_name.eq_ignore_ascii_case(repository));
    Ok(Some(PullRequestEvent {
        head_ref: same_repository.then_some(head.name),
        base_sha: base.sha,
        head_sha: head.sha,
    }))
}

pub fn check_proposal(
    head_ref: &str,
    changes: &[Change],
    tree: &Tree,
) -> Result<(), HomebrewVerifyError> {
    let (kind, dir, suffix) = if let Some(suffix) = head_ref.strip_prefix(FORMULA_PROPOSAL_PREFIX) {
        (ItemKind::Formula, "Formula", suffix)
    } else if let Some(suffix) = head_ref.strip_prefix(CASK_PROPOSAL_PREFIX) {
        (ItemKind::Cask, "Casks", suffix)
    } else {
        return Ok(());
    };
    let scope = || HomebrewVerifyError::ProposalScope {
        kind,
        head_ref: head_ref.to_owned(),
        name: suffix.to_owned(),
    };
    FormulaName::parse(suffix).map_err(|_| scope())?;
    let path = format!("{dir}/{suffix}.rb");
    match changes {
        [only]
            if only.path == path
                && only.kind != ChangeKind::Deleted
                && matches!(
                    tree.get(&path),
                    Some(EntryKind::File | EntryKind::Executable)
                ) =>
        {
            Ok(())
        }
        _ => Err(scope()),
    }
}

#[cfg(test)]
mod tests {
    use super::same_repository_head;

    #[test]
    fn refuses_event_without_pull_request() {
        assert!(same_repository_head(r#"{"action":"opened"}"#, "owner/repo").is_err());
        assert!(same_repository_head(r#"{"pull_request":null}"#, "owner/repo").is_err());
    }
}
