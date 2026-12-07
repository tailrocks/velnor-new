// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    Access, CargoCommand, Job, PermissionScope, ReleaseAsset, ReleaseAssetPart, RepoFacts, Step,
    StepKind,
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
        let parts = restores(assets)
            .chain([
                ReleaseAssetPart::Check,
                ReleaseAssetPart::Token(sources.clone()),
                ReleaseAssetPart::Fetch,
            ])
            .chain(saves(assets));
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

fn restores(assets: &[ReleaseAsset]) -> impl Iterator<Item = ReleaseAssetPart> {
    (0..assets.len()).map(ReleaseAssetPart::Restore)
}

fn saves(assets: &[ReleaseAsset]) -> impl Iterator<Item = ReleaseAssetPart> {
    (0..assets.len()).map(ReleaseAssetPart::Save)
}

fn needs_assets(step: &Step) -> bool {
    matches!(step.kind, StepKind::TestSetup { .. })
        || (compiles(step) && !matches!(step.kind, StepKind::Cargo(CargoCommand::Deny { .. })))
        || matches!(
            step.kind,
            StepKind::Cargo(CargoCommand::NextestRunArchive { .. })
        )
}
