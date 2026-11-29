// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use velnor_model::{AllTrigger, ChangeSet, RepoFacts, RepoPath, RustRoot, RustSelection};

fn selection(
    facts: &RepoFacts,
    root: &RustRoot,
    paths: BTreeSet<RepoPath>,
) -> Option<RustSelection> {
    velnor_rust::select(
        facts,
        &ChangeSet {
            paths,
            ..ChangeSet::default()
        },
    )
    .remove(&root.manifest)
}

pub(super) fn changed_packages<'a>(
    facts: &RepoFacts,
    root: &RustRoot,
    differing: impl IntoIterator<Item = &'a str>,
) -> Option<BTreeSet<String>> {
    let prefix = root
        .manifest
        .parent()
        .map_or_else(String::new, |directory| format!("{directory}/"));
    let scope = crate::scope::Scope::new(&prefix, &facts.compile_inputs, Some(facts));
    let (inside, outside): (BTreeSet<_>, BTreeSet<_>) = differing
        .into_iter()
        .filter_map(|path| RepoPath::new(path).ok())
        .partition(|path| {
            scope.contains_bytes(path.as_str().as_bytes())
                || facts
                    .config
                    .inputs
                    .iter()
                    .any(|rule| rule.glob.matches(path))
        });
    for path in outside {
        let reaches = matches!(
            selection(facts, root, BTreeSet::from([path])),
            Some(RustSelection::All(trigger)) if !matches!(trigger, AllTrigger::UnknownPath(_))
        );
        if reaches {
            return None;
        }
    }
    match selection(facts, root, inside)? {
        RustSelection::None => Some(BTreeSet::new()),
        RustSelection::Some(packages) | RustSelection::All(AllTrigger::MostPackages(packages)) => {
            Some(packages.keys().map(ToString::to_string).collect())
        }
        RustSelection::All(_) => None,
    }
}
