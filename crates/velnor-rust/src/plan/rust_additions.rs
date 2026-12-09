// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_model::{RepoFacts, RunnerLabel, RustRoot, Step, StepKind};

use super::step;

pub(crate) fn rust_additions(
    facts: &RepoFacts,
    roots: &[&RustRoot],
    runner: &RunnerLabel,
) -> Vec<Step> {
    let mut steps = Vec::new();
    let declared = facts.toolchain.as_ref();
    if declared.is_none_or(|toolchain| toolchain.path.is_none()) {
        let mut components: Vec<String> =
            declared.map_or_default(|toolchain| toolchain.components.clone());
        if declared.is_some_and(|toolchain| toolchain.profile.as_deref() == Some("default")) {
            components.push("rust-docs".to_owned());
        }
        components.extend(["rustfmt".to_owned(), "clippy".to_owned()]);
        components.sort();
        components.dedup();
        let needed: BTreeSet<&str> = roots
            .iter()
            .flat_map(|root| &root.build_target.named)
            .map(|(_, target)| target.as_str())
            .collect();
        let host = if facts.config.hosted_runners.contains(runner) {
            match runner.as_str() {
                velnor_model::RUNNER_X64 => Some("x86_64-unknown-linux-gnu"),
                velnor_model::RUNNER_ARM64 => Some("aarch64-unknown-linux-gnu"),
                _ => None,
            }
        } else {
            None
        };
        let mut seen = BTreeSet::new();
        let mut targets: Vec<String> = declared
            .into_iter()
            .flat_map(|toolchain| &toolchain.targets)
            .filter(|target| {
                needed.contains(target.as_str())
                    && Some(target.as_str()) != host
                    && seen.insert(target.as_str())
            })
            .cloned()
            .collect();
        targets.sort();
        for (kind, names) in [
            (StepKind::RustComponents(components.clone()), &components),
            (StepKind::RustTargets(targets.clone()), &targets),
        ] {
            if !names.is_empty() {
                steps.push(Step {
                    directory: roots.first().and_then(|root| root.manifest.parent()),
                    ..step(kind)
                });
            }
        }
    }
    steps
}
