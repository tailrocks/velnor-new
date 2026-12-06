// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    Access, AssetCache, CargoCommand, Job, PermissionScope, ReleaseAsset, ReleaseAssetPart,
    RepoFacts, Step, StepKind, When,
};

use crate::plan::step;
use crate::private_fetch::{
    after_trusted_setup, compiles, shared_gate, status, token_mint, tokens_first,
};

pub(crate) fn insert(facts: &RepoFacts, jobs: &mut [Job]) {
    let config = &facts.config;
    let (Some(sources), false) = (&config.private_sources, config.release_assets.is_empty()) else {
        return;
    };
    let early = tokens_first(facts);
    for job in jobs {
        let Some(first) = job.steps.iter().position(needs_assets) else {
            continue;
        };
        let (at, when, gate) = if early {
            let at = after_trusted_setup(&job.steps[..first]);
            (
                at,
                When::Success,
                job.steps.get(at).and_then(|step| step.gate.clone()),
            )
        } else {
            (
                first,
                status(job.steps.iter().filter(|step| compiles(step))),
                shared_gate(job.steps.iter().filter(|step| needs_assets(step))),
            )
        };
        let assets = &config.release_assets;
        let cache = if early {
            AssetCache::Private
        } else {
            AssetCache::Off
        };
        let parts = restores(assets, cache)
            .chain([
                ReleaseAssetPart::Check(cache),
                ReleaseAssetPart::Token(sources.clone(), token_mint(facts), cache),
                ReleaseAssetPart::Fetch,
            ])
            .chain(saves(assets, cache));
        let privacy = (cache == AssetCache::Private
            && !job.steps[..at]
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
                when,
                ..step(kind)
            })
            .collect();
        job.steps.splice(at..at, phase);
        job.permissions
            .0
            .insert(PermissionScope::PullRequests, Access::Read);
    }
}

fn restores(assets: &[ReleaseAsset], cache: AssetCache) -> impl Iterator<Item = ReleaseAssetPart> {
    (0..assets.len())
        .filter(move |_| cache == AssetCache::Private)
        .map(ReleaseAssetPart::Restore)
}

fn saves(assets: &[ReleaseAsset], cache: AssetCache) -> impl Iterator<Item = ReleaseAssetPart> {
    (0..assets.len())
        .filter(move |_| cache == AssetCache::Private)
        .map(ReleaseAssetPart::Save)
}

fn needs_assets(step: &Step) -> bool {
    matches!(step.kind, StepKind::TestSetup { .. })
        || (compiles(step) && !matches!(step.kind, StepKind::Cargo(CargoCommand::Deny { .. })))
        || matches!(
            step.kind,
            StepKind::Cargo(CargoCommand::NextestRunArchive { .. })
        )
}
