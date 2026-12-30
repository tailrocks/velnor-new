// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::fs;
use std::path::Path;

use serde_json::Value;
use velnor_model::helper_gates::{VERDICT_RECORD_HELPER, PRIVATE_HANDOFF_HELPER};
use velnor_model::{RELEASE_WORKFLOW_PATH, RepoPath};

use crate::golden::{sample_dirs, samples};
use crate::pinned_generator_guard::{committed, pinned_snapshot};
use crate::private_sources_handoff::{ASSET, HANDOFF_SECTION, ci, image_with_assets, release};
use crate::release_fixture::{APP_MINT_FLOOR, RELEASE_HELPER_FLOOR};
use crate::release_yml_family_tag_push::tag_push_with_private_sources;
use crate::release_yml_private::release_at;
use crate::step_refs_sweep::gate_patch;
use crate::io_trust_snapshot::file;
use crate::io_trust_window::{mint_secrets, refusals, snapshot_of, token_exposures};
use crate::yaml_tree::document;

type Tree = (String, Value);

pub(crate) fn pin() -> Result<String, Box<dyn Error>> {
    Ok(format!("0.1.{}", gate_patch("release_app_slug")?.max(VERDICT_RECORD_HELPER.patch())))
}

pub(crate) fn handoff_pin() -> String {
    format!("0.1.{}", PRIVATE_HANDOFF_HELPER.patch().max(VERDICT_RECORD_HELPER.patch()))
}

fn tag_push(helper: &str) -> Result<Value, Box<dyn Error>> {
    let files = tag_push_with_private_sources(helper, true)?;
    Ok(document(files.get(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?)?)
}

pub(crate) fn built() -> Result<Vec<Tree>, Box<dyn Error>> {
    let four = ["Cargo.toml", "tools/Cargo.toml", "a/Cargo.toml", "b/Cargo.toml"];
    let assets = format!("{HANDOFF_SECTION}{ASSET}");
    let custom = HANDOFF_SECTION.replace("DEPS_APP_PRIVATE_KEY", "CUSTOM_APP_KEY");
    let pin = pin()?;
    Ok(vec![
        ("handoff-1-root".into(), ci(&four[..1], HANDOFF_SECTION)?),
        ("handoff-2-roots".into(), ci(&four[..2], HANDOFF_SECTION)?),
        ("handoff-4-roots".into(), ci(&four, HANDOFF_SECTION)?),
        ("handoff-custom-key".into(), ci(&four[..1], &custom)?),
        ("release-assets".into(), ci(&four[..1], &assets)?),
        ("image-assets".into(), image_with_assets()?),
        ("release-handoff".into(), release(HANDOFF_SECTION)?),
        ("release-plz-floor".into(), release_at(RELEASE_HELPER_FLOOR, true)?),
        ("release-plz-handoff".into(), release_at(&handoff_pin(), true)?),
        ("release-plz-pin".into(), release_at(&pin, true)?),
        ("tag-push-floor".into(), tag_push(APP_MINT_FLOOR)?),
        ("tag-push-handoff".into(), tag_push(&format!("0.1.{}", PRIVATE_HANDOFF_HELPER.patch()))?),
        ("tag-push-pin".into(), tag_push(&format!("0.1.{}", gate_patch("release_app_slug")?))?),
    ])
}

fn workflows_in(directory: &Path, prefix: &str) -> Result<Vec<Tree>, Box<dyn Error>> {
    let mut found = Vec::new();
    let Ok(entries) = fs::read_dir(directory) else {
        return Ok(found);
    };
    for entry in entries {
        let path = entry?.path();
        if path.extension().is_some_and(|extension| extension == "yml") {
            let stem = path.file_stem().and_then(|stem| stem.to_str()).ok_or("a workflow name is not UTF-8")?;
            let tree = document(&fs::read_to_string(&path)?).map_err(|error| format!("{}: {error}", path.display()))?;
            found.push((format!("{prefix}--{stem}"), tree));
        }
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found)
}

pub(crate) fn recorded() -> Result<Vec<Tree>, Box<dyn Error>> {
    let mut found = Vec::new();
    for sample in sample_dirs(&samples())? {
        let name = sample.file_name().and_then(|name| name.to_str()).ok_or("a sample name is not UTF-8")?.to_owned();
        found.extend(workflows_in(&sample.join("expected/.github/workflows"), &format!("sample--{name}"))?);
    }
    found.extend(workflows_in(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows"), "repo")?);
    Ok(found)
}

pub(crate) fn rendered_of(built: &[Tree], recorded: &[Tree]) -> Result<BTreeMap<RepoPath, String>, Box<dyn Error>> {
    let known: BTreeSet<String> = built.iter().chain(recorded).flat_map(|(_, tree)| mint_secrets(tree)).collect();
    let mut refused = Vec::new();
    for (name, tree) in built.iter().chain(recorded) {
        refused.extend(refusals(tree, &known).into_iter().map(|problem| format!("{name}: {problem}")));
    }
    for (name, tree) in built {
        refused.extend(token_exposures(tree).into_iter().map(|problem| format!("{name}: {problem}")));
    }
    if !refused.is_empty() {
        return Err(refused.join("\n").into());
    }
    let mut files = BTreeMap::new();
    for (name, tree) in built {
        let snapshot = snapshot_of(tree);
        if snapshot["jobs"].as_object().is_none_or(serde_json::Map::is_empty) {
            return Err(format!("{name} has no job that holds a secret").into());
        }
        files.extend([file(name, &snapshot)?]);
    }
    for (name, tree) in recorded {
        let snapshot = snapshot_of(tree);
        if snapshot["jobs"].as_object().is_some_and(|jobs| !jobs.is_empty()) {
            files.extend([file(name, &snapshot)?]);
        }
    }
    Ok(files)
}

pub(crate) fn rendered() -> Result<BTreeMap<RepoPath, String>, Box<dyn Error>> {
    let mut files = rendered_of(&built()?, &recorded()?)?;
    files.extend([file("pinned-generator", &pinned_snapshot(&document(&committed()?)?))?]);
    Ok(files)
}
