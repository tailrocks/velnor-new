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

fn absorb(
    selection: RustSelection,
    affected: &mut BTreeSet<String>,
    outside_scope: bool,
) -> Option<()> {
    match selection {
        RustSelection::None => {}
        RustSelection::Some(packages) | RustSelection::All(AllTrigger::MostPackages(packages)) => {
            affected.extend(packages.keys().map(ToString::to_string));
        }
        RustSelection::All(AllTrigger::UnknownPath(_)) if outside_scope => {}
        RustSelection::All(_) => return None,
    }
    Some(())
}

pub(in crate::io) fn changed_packages<'a>(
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
    let mut affected = BTreeSet::new();
    for path in outside {
        absorb(
            selection(facts, root, BTreeSet::from([path]))?,
            &mut affected,
            true,
        )?;
    }
    absorb(selection(facts, root, inside)?, &mut affected, false)?;
    Some(affected)
}
