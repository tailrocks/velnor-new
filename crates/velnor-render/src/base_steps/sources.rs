// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::RepoPath;

use crate::release_steps::shell_word;
use crate::rules::{MAX_RUN_CHARACTERS, RenderedStep};

const FETCH_ROOTS: &str = "velnor-ci sources fetch --roots";
pub(crate) fn fetch_chunks(manifests: &[RepoPath]) -> Vec<Vec<String>> {
    let budget = MAX_RUN_CHARACTERS
        - crate::helper_integrity::INVOCATION_PREFIX.len()
        - (FETCH_ROOTS.len() - "velnor-ci ".len());
    let mut chunks: Vec<Vec<String>> = vec![Vec::new()];
    let mut used = 0;
    for manifest in manifests {
        let word = manifest.parent().map_or_else(
            || ".".to_owned(),
            |directory| shell_word(&format!("./{directory}")),
        );
        let cost = word.chars().count() + 1;
        if used + cost > budget && used > 0 {
            chunks.push(Vec::new());
            used = 0;
        }
        used += cost;
        if let Some(last) = chunks.last_mut() {
            last.push(word);
        }
    }
    chunks
}

fn fetch_all_id(chunk: usize) -> String {
    if chunk == 0 {
        crate::gate::SOURCES_FETCH_ALL_STEP.to_owned()
    } else {
        format!("{}_{chunk}", crate::gate::SOURCES_FETCH_ALL_STEP)
    }
}

pub(super) fn last_fetch_all_id(manifests: &[RepoPath]) -> String {
    fetch_all_id(fetch_chunks(manifests).len() - 1)
}

fn fetch_all_steps(manifests: &[RepoPath], lane: crate::cargo::CargoLane) -> Vec<RenderedStep> {
    fetch_chunks(manifests)
        .into_iter()
        .enumerate()
        .map(|(chunk, roots)| RenderedStep {
            env: lane
                .cache_debug
                .then(crate::cargo::cache_debug_env)
                .into_iter()
                .chain(lane.offline.then(crate::cargo::offline_env))
                .collect(),
            id: Some(fetch_all_id(chunk)),
            name: if chunk == 0 {
                "Fetch the sources of every root".to_owned()
            } else {
                format!("Fetch the sources of every root part {}", chunk + 1)
            },
            condition: chunk.checked_sub(1).map(|previous| {
                format!(
                    "${{{{ steps.{}.outcome == 'success' }}}}",
                    fetch_all_id(previous)
                )
            }),
            continue_on_error: true,
            run: Some(format!(
                "{FETCH_ROOTS} {}",
                roots_argument(manifests, &roots, lane.literal_roots)
            )),
            ..RenderedStep::configured()
        })
        .collect()
}

fn roots_argument(manifests: &[RepoPath], roots: &[String], literal: bool) -> String {
    crate::source_roots::roots_env(manifests)
        .filter(|_| !literal)
        .map_or_else(|| roots.join(" "), |(name, _)| format!("${name}"))
}

pub(crate) fn sources_fetch_all(
    manifests: &[RepoPath],
    lane: crate::cargo::CargoLane,
) -> RenderedStep {
    fetch_all_steps(manifests, lane)
        .into_iter()
        .next()
        .unwrap_or_else(RenderedStep::generated)
}

pub(crate) fn sources_fetch_all_rest(
    manifests: &[RepoPath],
    lane: crate::cargo::CargoLane,
) -> Vec<RenderedStep> {
    fetch_all_steps(manifests, lane)
        .into_iter()
        .skip(1)
        .collect()
}

pub(crate) fn sources_fetch(position: usize, lane: crate::cargo::CargoLane) -> RenderedStep {
    let mut fetch = crate::cargo::cargo_fetch(lane);
    fetch.id = Some(crate::gate::sources_fetch_step(position));
    fetch.name = format!("Fetch the sources of root {position}");
    fetch.continue_on_error = true;
    fetch
}
