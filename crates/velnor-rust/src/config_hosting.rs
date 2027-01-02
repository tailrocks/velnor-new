// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fmt;

use velnor_model::{
    CratesMirror, HostedRunners, RunnerLabel, TestGroup, TestLane, looks_github_hosted,
};

use crate::error::Reason;

/// Why the `hosted` declarations of `.velnor/rust-ci.toml` are refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HostingError {
    /// A label spelled like a GitHub-hosted one, with no `hosted` key.
    Undeclared(String),
    /// One label declared hosted in one place and self-hosted in another.
    Conflict(String),
    /// `hosted = true` on a self-hosted scale-set label.
    ScaleSetHosted(String),
    /// A test group with `hosted` but no `runner`.
    NoRunner(String),
    SelfHostedOnly(&'static str),
    CredentialRunnerAlone,
    GateUndeclared(String),
    GateRouted,
    GateHosted(String),
    GateShares {
        gate: String,
        key: &'static str,
    },
}

impl fmt::Display for HostingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Undeclared(label) => write!(
                f,
                "runner {label} looks GitHub-hosted; declare `hosted = true` (open to fork pull requests) or `hosted = false` (fenced) in rust-ci.toml"
            ),
            Self::Conflict(label) => write!(
                f,
                "runner {label} is declared both hosted and self-hosted; one label has one `hosted` value"
            ),
            Self::ScaleSetHosted(label) => write!(
                f,
                "runner {label} is a self-hosted scale-set label, so `hosted = true` is refused: a job on it runs on the node-shared pool and is never open to fork pull requests; remove `hosted = true` (or use `hosted = false`), or keep `hosted = true` only on a GitHub-hosted label such as ubuntu-26.04 for confined provenance jobs"
            ),
            Self::NoRunner(group) => write!(f, "test group {group} sets `hosted` without `runner`"),
            Self::SelfHostedOnly(why) => write!(f, "self_hosted_only = true {why}"),
            Self::CredentialRunnerAlone => write!(
                f,
                "`credential_runner` needs `self_hosted_only = true`; without it the jobs it names run on the GitHub-hosted default"
            ),
            Self::GateUndeclared(label) => write!(
                f,
                "gate_runner {label} is not declared ephemeral: write `gate_runner = {{ labels = [\"{label}\"], ephemeral = true }}` only when every runner of that label is ephemeral (one job on a fresh runner, destroyed after it); generation cannot verify that"
            ),
            Self::GateRouted => f.write_str("`gate_runner` cannot be combined with `[ci] route_by_job_authority`, which moves the jobs of the gate to `fork_runner`"),
            Self::GateHosted(label) => write!(
                f,
                "gate_runner {label} looks GitHub-hosted: the gate runs the `Required` and `Cache maintenance` jobs, so it must be a self-hosted pool of its own"
            ),
            Self::GateShares { gate, key } => write!(
                f,
                "gate_runner {gate} is the same pool as {key}: the gate runs the `Required` and `Cache maintenance` jobs, so the only other key that may name its pool is image.control_runner"
            ),
        }
    }
}

/// Decides which labels are open to fork pull requests. Only an explicit `hosted = true`
/// opens one, so an unknown, custom or undeclared label stays fenced. An undeclared label
/// that is spelled like a GitHub-hosted one is refused: the repository must say which it is.
/// The default `runner` (key absent) is `ubuntu-26.04` and counts as declared.
pub(crate) fn resolve(
    runner: (&RunnerLabel, Option<bool>),
    mirror: Option<&CratesMirror>,
    (groups, lanes): (&[TestGroup], &[TestLane]),
) -> Result<HostedRunners, Reason> {
    let mut uses = vec![runner];
    uses.extend(mirror.map(|mirror| (&mirror.runner, Some(false))));
    for group in groups {
        match (&group.runner, group.hosted) {
            (Some(label), declared) => uses.push((label, declared)),
            (None, Some(_)) => {
                return Err(Reason::Hosting(HostingError::NoRunner(
                    group.name.to_string(),
                )));
            }
            (None, None) => {}
        }
    }
    uses.extend(lanes.iter().filter_map(|lane| {
        let runner = lane.job.parallel()?.runner.as_ref()?;
        Some((&runner.label, runner.hosted))
    }));
    let mut declared: BTreeMap<String, (bool, &RunnerLabel)> = BTreeMap::new();
    if let Some((label, _)) = uses.iter().find(|(label, hosted)| {
        *hosted == Some(true) && HostedRunners::is_self_hosted_scale_set(label.as_str())
    }) {
        return Err(Reason::Hosting(HostingError::ScaleSetHosted(
            label.to_string(),
        )));
    }
    for (label, hosted) in uses
        .iter()
        .filter_map(|(label, hosted)| Some((*label, (*hosted)?)))
    {
        let key = label.as_str().to_ascii_lowercase();
        if declared
            .insert(key.clone(), (hosted, label))
            .is_some_and(|(was, _)| was != hosted)
        {
            return Err(Reason::Hosting(HostingError::Conflict(label.to_string())));
        }
    }
    if let Some((label, _)) = uses.iter().find(|(label, hosted)| {
        hosted.is_none()
            && looks_github_hosted(label.as_str())
            && !declared.contains_key(&label.as_str().to_ascii_lowercase())
    }) {
        return Err(Reason::Hosting(HostingError::Undeclared(label.to_string())));
    }
    let (hosted, self_hosted): (Vec<_>, Vec<_>) =
        declared.into_values().partition(|(hosted, _)| *hosted);
    Ok(
        HostedRunners::new(hosted.into_iter().map(|(_, label)| label.clone()).collect())
            .with_self_hosted(
                self_hosted
                    .into_iter()
                    .map(|(_, label)| label.clone())
                    .collect(),
            ),
    )
}
