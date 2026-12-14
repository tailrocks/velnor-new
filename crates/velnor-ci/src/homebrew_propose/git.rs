// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::HomebrewError;
use velnor_release::homebrew::{Decision, Existing, FormulaVersion, MAX_FORMULA_BYTES, decide};

use super::{BotIdentity, ProposalTarget};
use crate::error::CiError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiffTreeEntry {
    pub new_mode: String,
    pub status: String,
    pub path: String,
}

pub fn parse_diff_tree_raw(raw: &[u8]) -> Result<Vec<DiffTreeEntry>, CiError> {
    let mut entries = Vec::new();
    let mut rest = raw;
    while !rest.is_empty() {
        let Some(nul) = rest.iter().position(|byte| *byte == 0) else {
            return Err(CiError::new("malformed git diff-tree output"));
        };
        let meta = std::str::from_utf8(&rest[..nul])
            .map_err(|_| CiError::new("non-UTF-8 git diff-tree output"))?;
        rest = &rest[nul + 1..];
        let Some(path_nul) = rest.iter().position(|byte| *byte == 0) else {
            return Err(CiError::new("malformed git diff-tree path"));
        };
        let path = std::str::from_utf8(&rest[..path_nul])
            .map_err(|_| CiError::new("non-UTF-8 git diff-tree path"))?
            .to_owned();
        rest = &rest[path_nul + 1..];
        let meta = meta
            .strip_prefix(':')
            .ok_or_else(|| CiError::new("malformed git diff-tree metadata"))?;
        let parts: Vec<&str> = meta.split(' ').collect();
        if parts.len() != 5 {
            return Err(CiError::new("malformed git diff-tree metadata fields"));
        }
        entries.push(DiffTreeEntry {
            new_mode: parts[1].to_owned(),
            status: parts[4].to_owned(),
            path,
        });
    }
    Ok(entries)
}

#[derive(Debug)]
pub struct CommitMeta<'a> {
    pub author_name: &'a str,
    pub author_email: &'a str,
    pub committer_name: &'a str,
    pub committer_email: &'a str,
    pub message: &'a str,
}

pub fn validate_proposal_commit<T: ProposalTarget + ?Sized>(
    target: &T,
    tree_diff_raw: &[u8],
    meta: &CommitMeta<'_>,
    formula_bytes: &[u8],
    bot: &BotIdentity,
) -> Result<(Existing, FormulaVersion), CiError> {
    let kind = target.kind();
    let name = target.name();
    let dir = kind.dir_name();
    let label = kind.label();
    let branch_label = format!("velnor/{label}/{name}");
    let expected_path = format!("{dir}/{name}.rb");
    let entries = parse_diff_tree_raw(tree_diff_raw)?;
    match entries.as_slice() {
        [only]
            if only.path == expected_path
                && only.new_mode == "100644"
                && (only.status == "A" || only.status == "M") => {}
        _ => {
            return Err(CiError::new(format!(
                "{branch_label} has unexpected tree changes"
            )));
        }
    }
    if formula_bytes.len() > MAX_FORMULA_BYTES {
        return Err(CiError::new(format!(
            "{label} {name} exceeds {MAX_FORMULA_BYTES} bytes"
        )));
    }
    let text = std::str::from_utf8(formula_bytes)
        .map_err(|_| CiError::new(format!("{label} {name} in proposal commit is not UTF-8")))?;
    let existing = target
        .classify(text)
        .map_err(|error| CiError::new(format!("{branch_label}: {error}")))?;
    let Existing::Present(existing_identity, _) = &existing else {
        return Err(CiError::new(format!(
            "{branch_label} has no consistent release version"
        )));
    };
    let expected_login = bot.login();
    let expected_email = bot.email();
    if meta.author_name != expected_login
        || meta.author_email != expected_email
        || meta.committer_name != expected_login
        || meta.committer_email != expected_email
    {
        return Err(CiError::new(format!(
            "{branch_label} commit author or committer is not {expected_login}"
        )));
    }
    let expected_message = bot.commit_message(name, &existing_identity.identity.version);
    if meta.message.trim_end_matches('\n') != expected_message.trim_end_matches('\n') {
        return Err(CiError::new(format!(
            "{branch_label} commit message does not match expected subject and trailer"
        )));
    }
    let version = existing_identity.identity.version.clone();
    Ok((existing, version))
}

pub fn check_ordering<T: ProposalTarget + ?Sized>(
    existing: &Existing,
    candidate_text: &str,
    target: &T,
    version: &FormulaVersion,
) -> Result<Decision, CiError> {
    match decide(existing, candidate_text, target, version) {
        Ok(decision) => Ok(decision),
        Err(error) => Err(CiError::new(match error {
            HomebrewError::Downgrade { .. } | HomebrewError::SameVersionChanged { .. } => {
                format!(
                    "a newer or different {} is already proposed or merged",
                    target.name()
                )
            }
            other => other.to_string(),
        })),
    }
}
