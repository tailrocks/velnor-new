// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    Access, CacheKey, CargoCommand, DenyCheck, FetchedManifest, Gate, GateNeed, Job,
    PermissionScope, PlanFrom, RepoFacts, RepoPath, RootSlug, Step, StepKind, When,
};

use crate::plan::step;

pub(crate) mod handoff;

// helper-gate: first in tools-v0.1.116 via 18440c1489
const LISTED_MANIFESTS_HELPER: (u64, u64, u64) = (0, 1, 116);

// helper-gate: first in tools-v0.1.131 via bf230dce86
const PINNED_FETCH_HELPER: (u64, u64, u64) = (0, 1, 131);

fn pins_fetch_toolchain(facts: &RepoFacts) -> bool {
    facts
        .helper
        .as_ref()
        .is_some_and(|helper| helper.version().at_least(PINNED_FETCH_HELPER))
}

pub(crate) fn lists_manifests(facts: &RepoFacts) -> bool {
    facts
        .helper
        .as_ref()
        .is_some_and(|helper| helper.version().at_least(LISTED_MANIFESTS_HELPER))
}

pub(crate) fn after_trusted_setup(steps: &[Step]) -> usize {
    steps
        .iter()
        .position(|step| !step.kind.is_trusted_setup())
        .unwrap_or(steps.len())
}

pub(crate) fn insert(facts: &RepoFacts, jobs: &mut [Job]) {
    let Some(sources) = facts.config.private_sources.as_ref() else {
        return;
    };
    for job in jobs {
        let Some(first) = job.steps.iter().position(compiles) else {
            continue;
        };
        let first = job.steps[..first]
            .iter()
            .position(|step| matches!(step.kind, StepKind::TestSetup { .. }))
            .unwrap_or(first);
        let gate = shared_gate(job.steps.iter().filter(|step| runs_repository_code(step)));
        let listed = lists_manifests(facts);
        let manifests = fetched_manifests(&job.steps, listed && gate.is_none());
        let cached: Vec<RootSlug> = job.steps[..first]
            .iter()
            .filter_map(|step| match &step.kind {
                StepKind::CacheRestore(CacheKey::Sources { lane, .. }) => Some(lane.slug().clone()),
                _ => None,
            })
            .collect();
        let (filled, filled_private) = filled(&job.steps, &manifests);
        let when = status(job.steps.iter().filter(|step| compiles(step)));
        job.steps.splice(
            first..first,
            advisory_fetch(&job.steps).into_iter().map(|kind| Step {
                gate: gate.clone(),
                when,
                ..step(kind)
            }),
        );
        let anonymous = sources.handoff().is_some();
        let rust_toolchain = if anonymous && pins_fetch_toolchain(facts) {
            rustup_toolchain(facts)
        } else {
            None
        };
        let after_tools = rust_toolchain.is_some();
        let fetch = StepKind::PrivateFetch {
            manifests,
            cached: cached.clone(),
            filled,
            filled_private,
            listed,
            anonymous,
            rust_toolchain,
        };
        let mut kinds = Vec::new();
        if !job
            .steps
            .iter()
            .any(|step| matches!(step.kind, StepKind::PrivateCheck))
        {
            kinds.push(StepKind::PrivateCheck);
        }
        kinds.extend(match sources.handoff() {
            Some(handoff) => handoff::consumer_kinds(&job.id, handoff),
            None => vec![StepKind::PrivateToken {
                sources: sources.clone(),
                cached,
            }],
        });
        let at = after_trusted_setup(&job.steps[..first]);
        let gate = job.steps.get(at).and_then(|step| step.gate.clone());
        let restores = hoist_sources_restores(&mut job.steps, at, first);
        let mut phase: Vec<Step> = kinds
            .into_iter()
            .map(|kind| Step {
                gate: gate.clone(),
                ..step(kind)
            })
            .collect();
        let token = phase.len() - 1;
        phase.splice(token..token, restores);
        let fetch = Step {
            gate: gate.clone(),
            ..step(fetch)
        };
        if after_tools {
            let opened = at + phase.len();
            job.steps.splice(at..at, phase);
            let fetched = after_tools_setup(&job.steps, opened);
            job.steps.insert(fetched, fetch);
        } else {
            phase.push(fetch);
            job.steps.splice(at..at, phase);
        }
        job.permissions
            .0
            .insert(PermissionScope::PullRequests, Access::Read);
        if sources.handoff().is_some() {
            job.permissions
                .0
                .insert(PermissionScope::Actions, Access::Read);
        }
    }
}

fn after_tools_setup(steps: &[Step], from: usize) -> usize {
    let bound = steps[from..]
        .iter()
        .position(runs_repository_code)
        .map_or(steps.len(), |code| from + code);
    let Some(install) = steps[from..bound].iter().position(|step| {
        matches!(
            step.kind,
            StepKind::InstallTools { .. } | StepKind::InstallMise
        )
    }) else {
        return from;
    };
    let installed = from + install;
    installed
        + steps[installed..bound]
            .iter()
            .take_while(|step| step.kind.is_tools_setup())
            .count()
}

fn rustup_toolchain(facts: &RepoFacts) -> Option<String> {
    facts
        .toolchain
        .as_ref()
        .and_then(|toolchain| toolchain.channel.clone())
        .or_else(|| {
            let rust = crate::mise::rust_tool(&facts.tools)?;
            facts
                .tools
                .tools
                .get(rust)?
                .requested
                .first()
                .map(|request| request.version.clone())
        })
}

pub(crate) fn fetched_manifests(steps: &[Step], conditional: bool) -> Vec<FetchedManifest> {
    let mut manifests: Vec<FetchedManifest> = Vec::new();
    for step in steps.iter().filter(|step| compiles(step)) {
        let path = manifest(step);
        let gate = step
            .gate
            .clone()
            .filter(|gate| conditional && gate.from != PlanFrom::ThisJob);
        match manifests.iter_mut().find(|known| known.path == path) {
            Some(known) => {
                known.selected_by = any_gate(known.selected_by.as_ref(), gate.as_ref());
            }
            None => manifests.push(FetchedManifest {
                path,
                selected_by: gate,
            }),
        }
    }
    manifests
}

pub(crate) fn filled(steps: &[Step], built: &[FetchedManifest]) -> (Vec<RepoPath>, bool) {
    let Some((every, private)) = steps.iter().find_map(|step| match &step.kind {
        StepKind::SourcesFetchAll { manifests, .. } => Some((manifests, step.private_repo)),
        _ => None,
    }) else {
        return (Vec::new(), false);
    };
    let built: Vec<RepoPath> = built.iter().map(|known| known.path.clone()).collect();
    if every.iter().all(|manifest| built.contains(manifest)) {
        return (Vec::new(), false);
    }
    let mut filled = built.clone();
    filled.extend(
        every
            .iter()
            .filter(|manifest| !built.contains(manifest))
            .cloned(),
    );
    (filled, private)
}

pub(crate) fn hoist_sources_restores(steps: &mut Vec<Step>, from: usize, to: usize) -> Vec<Step> {
    let (mut index, mut end, mut hoisted) = (from, to, Vec::new());
    while index < end {
        if matches!(
            steps[index].kind,
            StepKind::SourcesLocks(_) | StepKind::CacheRestore(CacheKey::Sources { .. })
        ) {
            hoisted.push(steps.remove(index));
            end -= 1;
        } else {
            index += 1;
        }
    }
    hoisted
}

/// The phase carries the status gate of the compile steps it serves. Under the implicit
/// `success()` an earlier failure (a Format diff) would skip the token and the fetch while the
/// `!cancelled()` compile steps still ran, offline, and buried the real error under a
/// "you are in the offline mode" failure. The order is unchanged, so the token still comes
/// before any repository code and is never in the environment of a compile step.
pub(crate) fn status<'a>(mut compiling: impl Iterator<Item = &'a Step>) -> When {
    if compiling.any(|step| step.when == When::NotCancelled) {
        When::NotCancelled
    } else {
        When::Success
    }
}

/// cargo-deny runs `--offline` once private sources are configured, so the advisory DB
/// must be fetched first. The DB is public: this step gets no token and no private config.
pub(crate) fn advisory_fetch(steps: &[Step]) -> Vec<StepKind> {
    let mut configs: Vec<Option<RepoPath>> = Vec::new();
    let denies = steps.iter().filter_map(|step| match &step.kind {
        StepKind::Cargo(CargoCommand::Deny { config, checks, .. })
            if checks
                .as_ref()
                .is_none_or(|checks| checks.contains(&DenyCheck::Advisories)) =>
        {
            Some(config.clone())
        }
        _ => None,
    });
    for config in denies {
        if !configs.contains(&config) {
            configs.push(config);
        }
    }
    if configs.is_empty() {
        Vec::new()
    } else {
        vec![StepKind::AdvisoryFetch { configs }]
    }
}

pub(crate) fn shared_gate<'a>(steps: impl Iterator<Item = &'a Step>) -> Option<Gate> {
    let mut gates = steps.map(|step| step.gate.as_ref());
    let first = gates.next()??;
    let mut shared = first.clone();
    for gate in gates {
        let gate = gate?;
        if *gate == shared {
            continue;
        }
        let selected = |gate: &Gate| {
            gate.slug == shared.slug
                && gate.from == shared.from
                && matches!(
                    gate.need,
                    GateNeed::Selected
                        | GateNeed::Doctests
                        | GateNeed::Docs
                        | GateNeed::PackageArgs
                )
        };
        if !(selected(gate) && selected(&shared)) {
            return None;
        }
        shared = Gate {
            need: GateNeed::Selected,
            packages: Vec::new(),
            unselected: false,
            ..shared
        };
    }
    Some(shared)
}

pub(crate) fn any_gate(first: Option<&Gate>, second: Option<&Gate>) -> Option<Gate> {
    let (first, second) = (first?, second?);
    if first == second {
        return Some(first.clone());
    }
    let selects = |gate: &Gate| {
        matches!(
            gate.need,
            GateNeed::Selected | GateNeed::Doctests | GateNeed::Docs | GateNeed::PackageArgs
        )
    };
    if first.from != second.from || !selects(first) || !selects(second) {
        return None;
    }
    let mut roots: Vec<RootSlug> = Vec::new();
    for slug in first.roots().chain(second.roots()) {
        if !roots.contains(slug) {
            roots.push(slug.clone());
        }
    }
    let mut rest = roots.into_iter();
    Some(Gate {
        slug: rest.next()?,
        need: GateNeed::Selected,
        packages: Vec::new(),
        unselected: false,
        also: rest.collect(),
        ..first.clone()
    })
}

fn manifest(step: &Step) -> RepoPath {
    if let StepKind::Cargo(CargoCommand::Deny { manifest, .. }) = &step.kind {
        return manifest.clone();
    }
    if let Some(manifest) = &step.manifest {
        return manifest.clone();
    }
    step.directory.as_ref().map_or_else(
        || RepoPath::from_static("Cargo.toml"),
        |directory| directory.child("Cargo.toml"),
    )
}

fn runs_repository_code(step: &Step) -> bool {
    compiles(step) || matches!(step.kind, StepKind::TestSetup { .. })
}

pub(crate) fn compiles(step: &Step) -> bool {
    match &step.kind {
        StepKind::Cargo(command) => !matches!(
            command,
            CargoCommand::FmtCheck | CargoCommand::Machete | CargoCommand::NextestRunArchive { .. }
        ),
        StepKind::GeneratorCheck { from_source } => *from_source,
        _ => false,
    }
}
