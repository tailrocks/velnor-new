// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use velnor_release::FormulaName;

use super::change::{Change, ChangeKind};
use super::error::HomebrewVerifyError;
use super::tree::{EntryKind, Tree};

const PROPOSAL_PREFIX: &str = "velnor/formula/";

#[derive(Deserialize)]
struct Event {
    pull_request: Option<PullRequest>,
}

#[derive(Deserialize)]
struct PullRequest {
    head: Head,
}

#[derive(Deserialize)]
struct Head {
    #[serde(rename = "ref")]
    name: String,
    repo: Option<HeadRepo>,
}

#[derive(Deserialize)]
struct HeadRepo {
    full_name: String,
}

pub fn same_repository_head(
    event: &str,
    repository: &str,
) -> Result<Option<String>, HomebrewVerifyError> {
    let event: Event = serde_json::from_str(event).map_err(|_| {
        HomebrewVerifyError::Malformed("GITHUB_EVENT_PATH is not a JSON event".to_owned())
    })?;
    Ok(event
        .pull_request
        .map(|request| request.head)
        .filter(|head| {
            head.repo
                .as_ref()
                .is_some_and(|repo| repo.full_name.eq_ignore_ascii_case(repository))
        })
        .map(|head| head.name))
}

pub fn check_proposal(
    head_ref: &str,
    changes: &[Change],
    tree: &Tree,
) -> Result<(), HomebrewVerifyError> {
    let Some(suffix) = head_ref.strip_prefix(PROPOSAL_PREFIX) else {
        return Ok(());
    };
    let scope = || HomebrewVerifyError::ProposalScope {
        head_ref: head_ref.to_owned(),
        name: suffix.to_owned(),
    };
    FormulaName::parse(suffix).map_err(|_| scope())?;
    let path = format!("Formula/{suffix}.rb");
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
