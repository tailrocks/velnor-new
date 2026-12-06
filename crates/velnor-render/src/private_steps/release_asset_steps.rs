// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{AssetCache, PrivateSources, ReleaseAsset, ReleaseAssetPart, TokenMint};

use crate::private_steps::{PRIVATE_REPOSITORY, app_token, token_allowed};
use crate::release_steps::shell_word;
use crate::rules::{RenderedStep, Value};
use crate::steps::{CACHE_RESTORE, CACHE_SAVE};

pub(crate) const TOKEN_STEP: &str = "release-assets-token";
const CHECK_STEP: &str = "release-assets-check";

pub(crate) fn render(assets: &[ReleaseAsset], part: &ReleaseAssetPart) -> RenderedStep {
    match part {
        ReleaseAssetPart::Restore(index) => restore(&assets[*index], *index),
        ReleaseAssetPart::Check(cache) => check(assets, *cache),
        ReleaseAssetPart::Token(sources, mint, cache) => token(sources, *mint, assets, *cache),
        ReleaseAssetPart::Fetch => fetch(assets),
        ReleaseAssetPart::Save(index) => save(&assets[*index], *index),
    }
}

fn cache_step(index: usize) -> String {
    format!("release-asset-{index}")
}

fn any_miss(assets: &[ReleaseAsset], cache: AssetCache) -> Option<String> {
    let misses: Vec<String> = (0..assets.len())
        .map(|index| format!("steps.{}.outputs.cache-hit != 'true'", cache_step(index)))
        .collect();
    (cache == AssetCache::Private).then(|| format!("({})", misses.join(" || ")))
}

fn cache_with(asset: &ReleaseAsset) -> Vec<(String, Value)> {
    vec![
        (
            "path".to_owned(),
            Value::Text(format!("{}/{}", asset.dest, asset.name)),
        ),
        (
            "key".to_owned(),
            Value::Text(format!("release-asset-{}", asset.sha256)),
        ),
    ]
}

fn restore(asset: &ReleaseAsset, index: usize) -> RenderedStep {
    RenderedStep {
        id: Some(cache_step(index)),
        name: format!("Restore the release asset {}", asset.name),
        condition: Some(format!("${{{{ {PRIVATE_REPOSITORY} }}}}")),
        uses: Some(CACHE_RESTORE.to_owned()),
        with: cache_with(asset),
        ..RenderedStep::default()
    }
}

fn save(asset: &ReleaseAsset, index: usize) -> RenderedStep {
    RenderedStep {
        name: format!("Save the verified release asset {}", asset.name),
        condition: Some(format!(
            "${{{{ {PRIVATE_REPOSITORY} && steps.{}.outputs.cache-hit != 'true' }}}}",
            cache_step(index)
        )),
        continue_on_error: true,
        uses: Some(CACHE_SAVE.to_owned()),
        with: cache_with(asset),
        ..RenderedStep::default()
    }
}

fn check(assets: &[ReleaseAsset], cache: AssetCache) -> RenderedStep {
    let mut step = crate::private_steps::check();
    step.id = Some(CHECK_STEP.to_owned());
    step.condition = Some(match any_miss(assets, cache) {
        Some(miss) => format!("${{{{ github.event_name == 'merge_group' && {miss} }}}}"),
        None => "${{ github.event_name == 'merge_group' }}".to_owned(),
    });
    step
}

fn token(
    sources: &PrivateSources,
    mint: TokenMint,
    assets: &[ReleaseAsset],
    cache: AssetCache,
) -> RenderedStep {
    let mut repositories: Vec<&str> = Vec::new();
    for asset in assets {
        if !repositories.contains(&asset.repo.as_str()) {
            repositories.push(&asset.repo);
        }
    }
    RenderedStep {
        id: Some(TOKEN_STEP.to_owned()),
        name: "Create a read-only token for the private release assets".to_owned(),
        condition: Some(match any_miss(assets, cache) {
            Some(miss) => format!("${{{{ {miss} && ({}) }}}}", token_allowed(CHECK_STEP)),
            None => format!("${{{{ {} }}}}", token_allowed(CHECK_STEP)),
        }),
        ..app_token(sources, &assets[0].owner, &repositories, mint)
    }
}

fn fetch(assets: &[ReleaseAsset]) -> RenderedStep {
    let arguments: Vec<String> = assets
        .iter()
        .map(|asset| format!("--asset {}", shell_word(&asset.argument())))
        .collect();
    RenderedStep {
        name: "Fetch the release assets, then drop the token".to_owned(),
        env: vec![
            (
                "VELNOR_PRIVATE_TOKEN".to_owned(),
                Value::Expr(format!("${{{{ steps.{TOKEN_STEP}.outputs.token }}}}")),
            ),
            (
                "VELNOR_API_URL".to_owned(),
                Value::Expr("${{ github.api_url }}".to_owned()),
            ),
        ],
        run: Some(format!("velnor-ci fetch-assets {}", arguments.join(" "))),
        ..RenderedStep::default()
    }
}
