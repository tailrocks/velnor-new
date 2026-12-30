// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use crate::report::LaneMetrics;
use crate::telemetry::{Compilation, Invocation};

pub(crate) fn workspace(
    metrics: &LaneMetrics,
    invocation: &Invocation,
    event: &Compilation,
    same_lock: bool,
) -> String {
    let identities = same_lock.then(|| workspace_identities(metrics, invocation, event));
    let identical = identities.as_ref().is_some_and(|identities| {
        identities.values().next().is_some_and(|first| {
            !first.is_empty()
                && identities.len() > 1
                && identities.values().all(|seen| seen == first)
        })
    });
    if !same_lock || identical {
        return format!(
            "{}: {} v{} compiled despite usable restored inputs{}",
            invocation.root,
            event.package,
            event.version,
            crate::restored_units::cargo_reason(event)
        );
    }
    let seen = identities
        .unwrap_or_default()
        .values()
        .flatten()
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>();
    format!(
        "{}: cannot verify restored-input reuse for {} v{}: {}; the restore does not show a matching unit{}",
        invocation.root,
        event.package,
        event.version,
        if seen.is_empty() {
            "no unit identity recorded".to_owned()
        } else {
            seen.join(", ")
        },
        crate::restored_units::cargo_reason(event)
    )
}

fn workspace_identities(
    metrics: &LaneMetrics,
    invocation: &Invocation,
    event: &Compilation,
) -> BTreeMap<usize, BTreeSet<String>> {
    metrics
        .invocations
        .iter()
        .enumerate()
        .filter(|(_, other)| {
            other.root == invocation.root && other.restored_target_usable != Some(false)
        })
        .filter_map(|(index, other)| {
            let matching = other.compilations.iter().any(|compilation| {
                compilation.workspace
                    && compilation.unchanged
                    && compilation.package == event.package
                    && compilation.version == event.version
            });
            matching.then(|| {
                let identities = other
                    .artifacts
                    .iter()
                    .filter(|artifact| !artifact.fresh)
                    .filter(|artifact| {
                        crate::cargo_package::PackageIdentity::parse(&artifact.package_id)
                            .is_some_and(|package| {
                                package.name == event.package && package.version == event.version
                            })
                    })
                    .filter_map(|artifact| crate::observed_units::identity(other, artifact))
                    .collect();
                (index, identities)
            })
        })
        .collect()
}
