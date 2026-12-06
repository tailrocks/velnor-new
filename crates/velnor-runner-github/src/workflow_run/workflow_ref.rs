// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_resource_probe::workflow_ref::{split_qualified, strip_known_revision};

use super::{RootWorkflowPath, WorkflowRun};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkflowRefKind {
    Branch,

    Tag,

    PullRequest,

    MergeQueue,

    Commit,

    Other,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VerifiedJobWorkflowRef {
    pub full_ref: String,

    pub owner_name: String,

    pub repository_name: String,

    pub workflow_path: String,

    pub reference: String,

    pub kind: WorkflowRefKind,
}

struct ParsedWorkflowRef<'a> {
    owner_name: &'a str,
    repository_name: &'a str,
    workflow_path: &'a str,
    reference: &'a str,
    kind: WorkflowRefKind,
}

pub(super) fn workflow_source<'a>(
    run: &'a WorkflowRun,
    root: &RootWorkflowPath,
    full_ref: &str,
) -> Option<(VerifiedJobWorkflowRef, Option<&'a str>)> {
    let parsed = parse(full_ref)?;
    if root_matches(&parsed, run, root) {
        return Some((verified(full_ref, &parsed), None));
    }
    run.referenced_workflows
        .iter()
        .find(|workflow| {
            referenced_matches(
                &parsed,
                &workflow.path,
                workflow.reference.as_deref(),
                &workflow.sha,
            )
        })
        .map(|workflow| (verified(full_ref, &parsed), Some(workflow.sha.as_str())))
}

fn parse(value: &str) -> Option<ParsedWorkflowRef<'_>> {
    let (path, reference) = split_qualified(value)?;
    if invalid_text(reference) || (!reference.starts_with("refs/") && !valid_commit_sha(reference))
    {
        return None;
    }
    let mut parts = path.splitn(3, '/');
    let owner_name = parts.next()?;
    let repository_name = parts.next()?;
    let workflow_path = parts.next()?;
    if !valid_repository_name(owner_name)
        || !valid_repository_name(repository_name)
        || !valid_workflow_path(workflow_path)
    {
        return None;
    }
    Some(ParsedWorkflowRef {
        owner_name,
        repository_name,
        workflow_path,
        reference,
        kind: classify(reference),
    })
}

fn root_matches(
    job_ref: &ParsedWorkflowRef<'_>,
    run: &WorkflowRun,
    root: &RootWorkflowPath,
) -> bool {
    run.repository
        .owner
        .login
        .eq_ignore_ascii_case(job_ref.owner_name)
        && run
            .repository
            .name
            .eq_ignore_ascii_case(job_ref.repository_name)
        && root.as_str() == job_ref.workflow_path
        && root
            .appended_revision()
            .is_none_or(|revision| reference_matches(job_ref.reference, revision))
}

fn referenced_matches(
    job_ref: &ParsedWorkflowRef<'_>,
    api_ref: &str,
    explicit_reference: Option<&str>,
    source_sha: &str,
) -> bool {
    known_revisions(job_ref, explicit_reference, source_sha)
        .into_iter()
        .any(|revision| {
            strip_known_revision(api_ref, &[revision]).is_some_and(|api_path| {
                names_job_workflow(job_ref, api_path)
                    && ref_matches_api_path(job_ref, revision, explicit_reference, source_sha)
            })
        })
}

fn names_job_workflow(job_ref: &ParsedWorkflowRef<'_>, api_path: &str) -> bool {
    api_identity(api_path, None).is_some_and(|(owner, repository, workflow_path)| {
        owner.eq_ignore_ascii_case(job_ref.owner_name)
            && repository.eq_ignore_ascii_case(job_ref.repository_name)
            && workflow_path == job_ref.workflow_path
    })
}

fn known_revisions<'a>(
    job_ref: &ParsedWorkflowRef<'a>,
    explicit_reference: Option<&'a str>,
    source_sha: &'a str,
) -> Vec<&'a str> {
    let mut revisions = vec![job_ref.reference, source_sha];
    if let Some(reference) = explicit_reference {
        revisions.push(reference);
        revisions.extend(ref_name(reference));
    }
    if matches!(job_ref.kind, WorkflowRefKind::Branch) {
        revisions.extend(job_ref.reference.strip_prefix("refs/heads/"));
    }
    revisions
}

fn ref_matches_api_path(
    job_ref: &ParsedWorkflowRef<'_>,
    revision: &str,
    explicit_reference: Option<&str>,
    source_sha: &str,
) -> bool {
    match explicit_reference {
        Some(reference) => {
            reference_matches(job_ref.reference, reference)
                && (revision == source_sha
                    || path_revision_matches(job_ref.reference, revision, reference))
        }
        None => reference_matches(job_ref.reference, revision),
    }
}

fn api_identity<'a>(
    path: &'a str,
    fallback_repository: Option<(&'a str, &'a str)>,
) -> Option<(&'a str, &'a str, &'a str)> {
    let without_prefix = path.strip_prefix("./").unwrap_or(path);
    if let Some(offset) = without_prefix.find(".github/workflows/") {
        let prefix = &without_prefix[..offset];
        let workflow_path = &without_prefix[offset..];
        if prefix.is_empty() {
            let (owner, repository) = fallback_repository?;
            return Some((owner, repository, workflow_path));
        }
        let prefix = prefix.strip_suffix('/')?;
        let mut parts = prefix.split('/');
        let owner = parts.next()?;
        let repository = parts.next()?;
        if parts.next().is_some()
            || !valid_repository_name(owner)
            || !valid_repository_name(repository)
        {
            return None;
        }
        return Some((owner, repository, workflow_path));
    }
    None
}

fn reference_matches(job_reference: &str, api_reference: &str) -> bool {
    if api_reference.starts_with("refs/") {
        return job_reference == api_reference;
    }
    if matches!(classify(job_reference), WorkflowRefKind::Branch) {
        return job_reference
            .strip_prefix("refs/heads/")
            .is_some_and(|reference| reference == api_reference);
    }
    matches!(classify(job_reference), WorkflowRefKind::Commit) && job_reference == api_reference
}

fn path_revision_matches(
    job_reference: &str,
    api_revision: &str,
    explicit_reference: &str,
) -> bool {
    if api_revision.starts_with("refs/") {
        return job_reference == api_revision;
    }
    if matches!(classify(job_reference), WorkflowRefKind::Commit) {
        return job_reference == api_revision && job_reference == explicit_reference;
    }
    ref_name(explicit_reference).is_some_and(|name| name == api_revision)
}

fn ref_name(reference: &str) -> Option<&str> {
    reference
        .strip_prefix("refs/heads/")
        .or_else(|| reference.strip_prefix("refs/tags/"))
        .or_else(|| reference.strip_prefix("refs/"))
}

fn classify(reference: &str) -> WorkflowRefKind {
    if valid_commit_sha(reference) {
        WorkflowRefKind::Commit
    } else if reference
        .strip_prefix("refs/heads/")
        .is_some_and(|value| !value.is_empty())
    {
        WorkflowRefKind::Branch
    } else if reference
        .strip_prefix("refs/tags/")
        .is_some_and(|value| !value.is_empty())
    {
        WorkflowRefKind::Tag
    } else if reference
        .strip_prefix("refs/pull/")
        .is_some_and(valid_pull_ref)
    {
        WorkflowRefKind::PullRequest
    } else if reference
        .strip_prefix("refs/merge-queue/")
        .is_some_and(|value| !value.is_empty())
    {
        WorkflowRefKind::MergeQueue
    } else {
        WorkflowRefKind::Other
    }
}

fn valid_pull_ref(value: &str) -> bool {
    let Some((number, suffix)) = value.split_once('/') else {
        return false;
    };
    number.parse::<u64>().is_ok_and(|number| number > 0) && suffix == "merge"
}

fn verified(value: &str, parsed: &ParsedWorkflowRef<'_>) -> VerifiedJobWorkflowRef {
    VerifiedJobWorkflowRef {
        full_ref: value.to_owned(),
        owner_name: parsed.owner_name.to_owned(),
        repository_name: parsed.repository_name.to_owned(),
        workflow_path: parsed.workflow_path.to_owned(),
        reference: parsed.reference.to_owned(),
        kind: parsed.kind,
    }
}

fn valid_repository_name(value: &str) -> bool {
    !value.is_empty()
        && !matches!(value, "." | "..")
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
}

fn valid_workflow_path(path: &str) -> bool {
    let Some(suffix) = path.strip_prefix(".github/workflows/") else {
        return false;
    };
    !suffix.is_empty()
        && !invalid_text(suffix)
        && suffix
            .split('/')
            .all(|part| !matches!(part, "" | "." | ".."))
}

fn invalid_text(value: &str) -> bool {
    value.trim().is_empty() || value.chars().any(char::is_control)
}

fn valid_commit_sha(sha: &str) -> bool {
    matches!(sha.len(), 40 | 64) && sha.bytes().all(|byte| byte.is_ascii_hexdigit())
}
