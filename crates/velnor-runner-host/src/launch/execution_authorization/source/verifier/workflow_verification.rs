// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use velnor_runner_github::Transport;
use velnor_runner_github::workflow_run::{
    ComparedHookSourceFacts, RepositoryTarget, WorkflowRun, get_workflow_content,
};

use crate::config::{ApprovedJobAuthorityPolicy, ApprovedWorkflowSource, RepositoryConnection};
use crate::error::HostError;

use super::super::VerifiedWorkflowIdentity;
use super::claim::SourceClaim;
use super::fault::SourceFault;

#[derive(Clone, Copy)]
pub(super) struct WorkflowVerification<'a> {
    pub(super) connection: &'a RepositoryConnection,
    pub(super) policy: &'a ApprovedJobAuthorityPolicy,
    pub(super) claim: &'a SourceClaim,
    pub(super) owner: &'a str,
    pub(super) repository: &'a str,
    pub(super) target: RepositoryTarget<'a>,
    pub(super) run: &'a WorkflowRun,
    pub(super) compared: &'a ComparedHookSourceFacts,
}

pub(crate) struct VerifiedWorkflowClosure {
    pub(super) root_path: String,
    pub(super) leaf_path: String,
    pub(crate) identities: Vec<VerifiedWorkflowIdentity>,
}

pub(super) fn verify_workflow_closure<T>(
    input: WorkflowVerification<'_>,
    transport: &mut T,
    token: &str,
) -> Result<VerifiedWorkflowClosure, SourceFault>
where
    T: Transport + ?Sized,
{
    let WorkflowVerification {
        connection,
        policy,
        claim,
        owner,
        repository,
        target,
        run,
        compared,
    } = input;
    let workflow_inventory = policy
        .workflow_sources()
        .map(|workflow| (workflow.path(), workflow))
        .collect::<BTreeMap<_, _>>();
    let root_path = workflow_path(&claim.workflow_ref, owner, repository)?;
    let (leaf_ref, leaf_source_sha) = compared.job_workflow();
    if claim.job_workflow_ref != leaf_ref {
        return Err(HostError::Identity.into());
    }
    let leaf_path = workflow_path(leaf_ref, owner, repository)?;
    let root_sha = claim.workflow_sha.as_str();
    let leaf_sha = if leaf_path == root_path {
        if claim
            .workflow_source_sha
            .as_deref()
            .is_some_and(|sha| sha != root_sha)
            || leaf_source_sha.is_some()
        {
            return Err(HostError::Identity.into());
        }
        root_sha
    } else {
        let source_sha = leaf_source_sha.ok_or(HostError::Identity)?;
        if claim.workflow_source_sha.as_deref() != Some(source_sha) {
            return Err(HostError::Identity.into());
        }
        source_sha
    };
    let known = |path: &str| path == leaf_path || workflow_inventory.contains_key(path);
    let source_refs = workflow_sources(run, (owner, repository), (&root_path, root_sha), &known)?;
    if source_refs.get(&leaf_path).map(String::as_str) != Some(leaf_sha) {
        return Err(HostError::Identity.into());
    }
    ensure_approved_closure(&workflow_inventory, &root_path, &source_refs, connection)?;
    let identities = fetch_workflow_identities(
        connection,
        &workflow_inventory,
        &source_refs,
        target,
        transport,
        token,
    )?;
    Ok(VerifiedWorkflowClosure {
        root_path,
        leaf_path,
        identities,
    })
}

fn fetch_workflow_identities<T>(
    connection: &RepositoryConnection,
    inventory: &BTreeMap<&str, ApprovedWorkflowSource<'_>>,
    source_refs: &BTreeMap<String, String>,
    target: RepositoryTarget<'_>,
    transport: &mut T,
    token: &str,
) -> Result<Vec<VerifiedWorkflowIdentity>, SourceFault>
where
    T: Transport + ?Sized,
{
    let mut identities = Vec::with_capacity(source_refs.len());
    for (path, commit_sha) in source_refs {
        let approved = inventory.get(path.as_str()).ok_or(HostError::Identity)?;
        let content = get_workflow_content(transport, target, commit_sha, path, token)
            .map_err(SourceFault::content)?;
        if content.repository_id() != connection.repository_id
            || content.path() != path
            || content.commit_sha() != commit_sha
            || !approved.content_sha256().admits(content.content_sha256())
        {
            return Err(HostError::Identity.into());
        }
        identities.push(VerifiedWorkflowIdentity {
            repository_id: u64::try_from(connection.repository_id)
                .map_err(|_| HostError::Identity)?,
            path: path.clone(),
            commit_sha: content.commit_sha().to_owned(),
            tree_sha: content.tree_sha().to_owned(),
            blob_sha: content.blob_sha().to_owned(),
            content_sha256: content.content_sha256().to_owned(),
        });
    }
    Ok(identities)
}

fn workflow_sources(
    run: &WorkflowRun,
    (owner, repository): (&str, &str),
    (root_path, root_sha): (&str, &str),
    known: &dyn Fn(&str) -> bool,
) -> Result<BTreeMap<String, String>, HostError> {
    let mut sources = BTreeMap::new();
    insert_source_ref(&mut sources, root_path.to_owned(), root_sha.to_owned())?;
    for referenced in &run.referenced_workflows {
        let path = referenced_workflow_path(referenced, owner, repository, known)?;
        insert_source_ref(&mut sources, path, referenced.sha.clone())?;
    }
    Ok(sources)
}

pub(super) fn insert_source_ref(
    sources: &mut BTreeMap<String, String>,
    path: String,
    commit_sha: String,
) -> Result<(), HostError> {
    if sources.insert(path, commit_sha).is_some() {
        Err(HostError::Identity)
    } else {
        Ok(())
    }
}

pub(super) fn root_source_commit_matches(claim: &SourceClaim) -> bool {
    claim.workflow_sha == claim.tested_sha
}

fn workflow_path(value: &str, owner: &str, repository: &str) -> Result<String, HostError> {
    let path =
        velnor_resource_probe::workflow_ref::split_qualified(value).map_or(value, |(path, _)| path);
    checked_workflow_path(path, owner, repository)
}

fn referenced_workflow_path(
    referenced: &velnor_runner_github::workflow_run::ReferencedWorkflow,
    owner: &str,
    repository: &str,
    known: &dyn Fn(&str) -> bool,
) -> Result<String, HostError> {
    let reference = referenced.reference.as_deref().unwrap_or_default();
    let mut paths: Vec<String> = Vec::new();
    for revision in [
        reference,
        reference
            .strip_prefix("refs/heads/")
            .or_else(|| reference.strip_prefix("refs/tags/"))
            .unwrap_or_default(),
        referenced.sha.as_str(),
    ] {
        let candidate = velnor_resource_probe::workflow_ref::strip_known_revision(
            &referenced.path,
            &[revision],
        )
        .and_then(|path| checked_workflow_path(path, owner, repository).ok());
        if let Some(path) = candidate
            && !paths.contains(&path)
        {
            paths.push(path);
        }
    }
    match paths.as_slice() {
        [only] => Ok(only.clone()),
        [] => Err(HostError::Identity),
        _ => {
            let mut named = paths.into_iter().filter(|path| known(path));
            match (named.next(), named.next()) {
                (Some(path), None) => Ok(path),
                _ => Err(HostError::Identity),
            }
        }
    }
}

fn checked_workflow_path(path: &str, owner: &str, repository: &str) -> Result<String, HostError> {
    let path = path.strip_prefix("./").unwrap_or(path);
    let prefix = format!("{owner}/{repository}/");
    let path = path.strip_prefix(&prefix).unwrap_or(path);
    if path.starts_with(".github/workflows/")
        && !path
            .split('/')
            .any(|part| part.is_empty() || matches!(part, "." | ".."))
    {
        Ok(path.to_owned())
    } else {
        Err(HostError::Identity)
    }
}

fn ensure_approved_closure(
    inventory: &BTreeMap<&str, ApprovedWorkflowSource<'_>>,
    root_path: &str,
    source_refs: &BTreeMap<String, String>,
    connection: &RepositoryConnection,
) -> Result<(), HostError> {
    let mut pending = VecDeque::from([root_path.to_owned()]);
    let mut reachable = BTreeSet::new();
    while let Some(path) = pending.pop_front() {
        if !reachable.insert(path.clone()) {
            continue;
        }
        let workflow = inventory.get(path.as_str()).ok_or(HostError::Identity)?;
        if workflow.repository_id() != connection.repository_id {
            return Err(HostError::Identity);
        }
        for call in workflow.calls() {
            if call.repository_id() != connection.repository_id
                || inventory
                    .get(call.path())
                    .is_none_or(|target| target.content_sha256() != call.content_sha256())
            {
                return Err(HostError::Identity);
            }
            pending.push_back(call.path().to_owned());
        }
    }
    if !source_refs_match_approved_closure(&reachable, source_refs) {
        return Err(HostError::Identity);
    }
    Ok(())
}

pub(super) fn source_refs_match_approved_closure(
    reachable: &BTreeSet<String>,
    source_refs: &BTreeMap<String, String>,
) -> bool {
    let observed = source_refs.keys().cloned().collect::<BTreeSet<_>>();
    &observed == reachable
}

#[cfg(test)]
#[path = "workflow_verification/tests.rs"]
mod tests;
