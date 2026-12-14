// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    Access, CargoCommand, HandoffStep, Job, PermissionScope, ReleaseAsset, ReleaseAssetPart,
    RepoFacts, Step, StepKind, private_saves_allowed,
};

use crate::plan::step;
use crate::private_fetch::{after_trusted_setup, compiles};

pub(crate) fn insert(facts: &RepoFacts, jobs: &mut [Job]) {
    let config = &facts.config;
    let (Some(sources), false) = (&config.private_sources, config.release_assets.is_empty()) else {
        return;
    };
    for job in jobs {
        let Some(first) = job.steps.iter().position(needs_assets) else {
            continue;
        };
        let at = after_trusted_setup(&job.steps[..first]);
        let gate = job.steps.get(at).and_then(|step| step.gate.clone());
        let assets = &config.release_assets;
        if let Some(handoff) = sources.handoff() {
            open_assets(job, handoff.signing_public_key, at, gate.as_ref(), assets);
            continue;
        }
        let parts = restores(assets)
            .chain([
                ReleaseAssetPart::Check,
                ReleaseAssetPart::Token(sources.clone()),
                ReleaseAssetPart::Fetch,
            ])
            .chain(saves(facts, assets));
        let privacy = (!job.steps[..at]
            .iter()
            .any(|step| step.kind == StepKind::RepositoryPrivacy))
        .then_some(StepKind::RepositoryPrivacy);
        let phase: Vec<Step> = privacy
            .into_iter()
            .chain(parts.map(|part| StepKind::ReleaseAssets {
                assets: assets.clone(),
                part,
            }))
            .map(|kind| Step {
                gate: gate.clone(),
                ..step(kind)
            })
            .collect();
        job.steps.splice(at..at, phase);
        job.permissions
            .0
            .insert(PermissionScope::PullRequests, Access::Read);
    }
}

fn open_assets(
    job: &mut Job,
    signing_public_key: &str,
    at: usize,
    gate: Option<&velnor_model::Gate>,
    assets: &[ReleaseAsset],
) {
    let held = job.steps.iter_mut().find_map(|step| match &mut step.kind {
        StepKind::Handoff(HandoffStep::Open { assets, .. }) => Some(assets),
        _ => None,
    });
    if let Some(held) = held {
        *held = assets.to_vec();
        return;
    }
    let phase: Vec<Step> = [
        StepKind::Handoff(HandoffStep::Keygen),
        StepKind::Handoff(HandoffStep::Key),
        StepKind::Handoff(HandoffStep::Open {
            job_key: job.id.clone(),
            signing_public_key: signing_public_key.to_owned(),
            assets: assets.to_vec(),
        }),
    ]
    .into_iter()
    .map(|kind| Step {
        gate: gate.cloned(),
        ..step(kind)
    })
    .collect();
    job.steps.splice(at..at, phase);
    job.permissions
        .0
        .insert(PermissionScope::Actions, Access::Read);
}

fn restores(assets: &[ReleaseAsset]) -> impl Iterator<Item = ReleaseAssetPart> {
    (0..assets.len()).map(ReleaseAssetPart::Restore)
}

fn saves(facts: &RepoFacts, assets: &[ReleaseAsset]) -> impl Iterator<Item = ReleaseAssetPart> {
    let count = if private_saves_allowed(facts.helper.as_ref()) {
        assets.len()
    } else {
        0
    };
    (0..count).map(ReleaseAssetPart::Save)
}

fn needs_assets(step: &Step) -> bool {
    matches!(step.kind, StepKind::TestSetup { .. })
        || (compiles(step) && !matches!(step.kind, StepKind::Cargo(CargoCommand::Deny { .. })))
        || matches!(
            step.kind,
            StepKind::Cargo(CargoCommand::NextestRunArchive { .. })
        )
}
