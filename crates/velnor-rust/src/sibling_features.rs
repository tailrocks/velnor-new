// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod cfg_sets;

use std::collections::{BTreeMap, BTreeSet};

use cfg_sets::consistent_cfg_sets;

use velnor_model::{DependencyKind, RepoPath, RepoView, RustMetadata, RustPackage};

use crate::error::{DetectError, Reason};
use crate::harness::{enabled_features, tested_gated_harness_features};
use crate::toml_file::table;

pub(crate) fn requested_by_siblings(
    view: &RepoView,
    package: &RustPackage,
) -> Result<Vec<String>, DetectError> {
    let Some((workspace, metadata)) = workspace_metadata(view, package) else {
        return Ok(Vec::new());
    };
    let split_build = resolver_splits_build(view, workspace);
    let manifests: BTreeMap<&RepoPath, toml::Table> = metadata
        .members
        .iter()
        .filter_map(|member| {
            let parsed = table(view.files.get(&member.manifest)?).ok()?;
            Some((&member.manifest, parsed))
        })
        .collect();
    let mut requested = propagate_unconditional(metadata, &manifests, split_build, BTreeMap::new());
    if let Some(package_manifest) = manifests.get(&package.manifest) {
        let base_asked: Vec<String> = requested
            .get(&package.manifest)
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        let unconditional = enabled_features(package_manifest, &base_asked);
        let unsatisfied: Vec<Vec<String>> =
            tested_gated_harness_features(package_manifest, package)
                .into_iter()
                .filter(|req| {
                    !req.iter()
                        .all(|f| f.contains('/') || unconditional.contains(f))
                })
                .collect();
        if !unsatisfied.is_empty() {
            let forwards = conditional_forwards(metadata, &manifests, &requested, split_build);
            let mut all_cfgs = manifest_target_cfgs(&manifests);
            for (_, cfg, _, _) in &forwards {
                all_cfgs.insert(cfg.clone());
            }
            let all_cfgs_vec: Vec<String> = all_cfgs.into_iter().collect();
            for (target, cfg_expr, dep_name, feat) in forwards {
                for active_cfgs in consistent_cfg_sets(&cfg_expr, &all_cfgs_vec) {
                    let mut seed = requested.clone();
                    seed.entry(target).or_default().insert(feat.clone());
                    let sim = propagate_all(metadata, &manifests, split_build, &active_cfgs, seed);
                    let sim_asked: Vec<String> = sim
                        .get(&package.manifest)
                        .into_iter()
                        .flatten()
                        .cloned()
                        .collect();
                    let after = enabled_features(package_manifest, &sim_asked);
                    let changes_harness = unsatisfied
                        .iter()
                        .any(|req| req.iter().all(|f| f.contains('/') || after.contains(f)));
                    if changes_harness {
                        return Err(DetectError::invalid(
                            &package.manifest,
                            Reason::FeatureForwardedThroughTargetTable {
                                dependency: dep_name,
                                feature: feat,
                            },
                        ));
                    }
                }
            }
        }
    }
    Ok(requested
        .remove(&package.manifest)
        .unwrap_or_default()
        .into_iter()
        .collect())
}

fn propagate_unconditional<'a>(
    metadata: &'a RustMetadata,
    manifests: &BTreeMap<&'a RepoPath, toml::Table>,
    split_build: bool,
    mut requested: BTreeMap<&'a RepoPath, BTreeSet<String>>,
) -> BTreeMap<&'a RepoPath, BTreeSet<String>> {
    loop {
        let mut changed = false;
        for member in &metadata.members {
            let own = manifests.get(&member.manifest);
            let enabled = member_features(own, &requested, &member.manifest);
            for dependency in &member.dependencies {
                let Some(target) = dependency
                    .manifest
                    .as_ref()
                    .filter(|manifest| **manifest != member.manifest)
                    .and_then(|manifest| manifests.get_key_value(manifest))
                    .map(|(manifest, _)| *manifest)
                else {
                    continue;
                };
                if split_build && dependency.kind == DependencyKind::Build {
                    continue;
                }
                let mut wanted = dependency.features.clone();
                if let (Some(parsed), Some(enabled)) = (own, &enabled) {
                    let (mut plain, conditional) = dependency_keys(
                        parsed,
                        dependency.name.as_str(),
                        dependency.kind,
                        dependency.rename.as_deref(),
                        split_build,
                    );
                    if let Some(rename) = &dependency.rename
                        && !conditional.iter().any(|(_, keys)| keys.contains(rename))
                    {
                        plain.insert(rename.clone());
                    }
                    if plain.is_empty() && conditional.is_empty() {
                        plain.insert(dependency.name.to_string());
                    }
                    wanted.extend(forwarded_features(parsed, enabled, &plain));
                }
                let slot = requested.entry(target).or_default();
                for feature in wanted {
                    changed |= slot.insert(feature);
                }
            }
        }
        if !changed {
            return requested;
        }
    }
}

fn propagate_all<'a>(
    metadata: &'a RustMetadata,
    manifests: &BTreeMap<&'a RepoPath, toml::Table>,
    split_build: bool,
    active_cfgs: &BTreeSet<String>,
    mut requested: BTreeMap<&'a RepoPath, BTreeSet<String>>,
) -> BTreeMap<&'a RepoPath, BTreeSet<String>> {
    loop {
        requested = propagate_unconditional(metadata, manifests, split_build, requested);
        let mut changed = false;
        for (target, cfg_expr, _, feat) in
            conditional_forwards(metadata, manifests, &requested, split_build)
        {
            if active_cfgs.contains(&cfg_expr) {
                changed |= requested.entry(target).or_default().insert(feat);
            }
        }
        if !changed {
            return requested;
        }
    }
}

fn manifest_target_cfgs(manifests: &BTreeMap<&RepoPath, toml::Table>) -> BTreeSet<String> {
    manifests
        .values()
        .filter_map(|table| table.get("target").and_then(toml::Value::as_table))
        .flat_map(toml::Table::keys)
        .cloned()
        .collect()
}

fn conditional_forwards<'a>(
    metadata: &'a RustMetadata,
    manifests: &BTreeMap<&'a RepoPath, toml::Table>,
    requested: &BTreeMap<&'a RepoPath, BTreeSet<String>>,
    split_build: bool,
) -> Vec<(&'a RepoPath, String, String, String)> {
    let mut forwards = Vec::new();
    for member in &metadata.members {
        let own = manifests.get(&member.manifest);
        let enabled = member_features(own, requested, &member.manifest);
        let (Some(parsed), Some(enabled)) = (own, &enabled) else {
            continue;
        };
        for dependency in &member.dependencies {
            let Some(target) = dependency
                .manifest
                .as_ref()
                .filter(|manifest| **manifest != member.manifest)
                .and_then(|manifest| manifests.get_key_value(manifest))
                .map(|(manifest, _)| *manifest)
            else {
                continue;
            };
            if split_build && dependency.kind == DependencyKind::Build {
                continue;
            }
            let (_, conditional) = dependency_keys(
                parsed,
                dependency.name.as_str(),
                dependency.kind,
                dependency.rename.as_deref(),
                split_build,
            );
            for (cfg_expr, keys) in conditional {
                for (dep_name, feat) in forwarded_feature_pairs(parsed, enabled, &keys) {
                    forwards.push((target, cfg_expr.clone(), dep_name, feat));
                }
            }
        }
    }
    forwards
}

fn member_features(
    manifest: Option<&toml::Table>,
    requested: &BTreeMap<&RepoPath, BTreeSet<String>>,
    member: &RepoPath,
) -> Option<BTreeSet<String>> {
    manifest.map(|parsed| {
        let asked: Vec<String> = requested
            .get(member)
            .into_iter()
            .flatten()
            .cloned()
            .collect();
        enabled_features(parsed, &asked)
    })
}

fn workspace_metadata<'a>(
    view: &'a RepoView,
    package: &RustPackage,
) -> Option<(&'a RepoPath, &'a RustMetadata)> {
    view.rust_metadata.iter().find(|(_, metadata)| {
        metadata
            .members
            .iter()
            .any(|member| member.manifest == package.manifest)
    })
}

fn resolver_splits_build(view: &RepoView, workspace: &RepoPath) -> bool {
    let Some(manifest) = view
        .files
        .get(workspace)
        .and_then(|bytes| table(bytes).ok())
    else {
        return false;
    };
    let text = |section: &str, key: &str| {
        manifest
            .get(section)
            .and_then(|value| value.get(key))
            .and_then(toml::Value::as_str)
            .map(str::to_owned)
    };
    match text("workspace", "resolver").or_else(|| text("package", "resolver")) {
        Some(resolver) => resolver != "1",
        None => edition(&manifest).is_some_and(|edition| edition.as_str() >= "2021"),
    }
}

pub(crate) fn plain_names_need_root_package(view: &RepoView, workspace: &RepoPath) -> bool {
    !resolver_splits_build(view, workspace)
        && view
            .files
            .get(workspace)
            .and_then(|bytes| table(bytes).ok())
            .is_some_and(|manifest| manifest.contains_key("package"))
}

fn edition(manifest: &toml::Table) -> Option<String> {
    let declared = manifest.get("package")?.get("edition")?;
    let inherited = declared
        .get("workspace")
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    let value = if inherited {
        manifest.get("workspace")?.get("package")?.get("edition")?
    } else {
        declared
    };
    value.as_str().map(str::to_owned)
}

fn dependency_keys(
    manifest: &toml::Table,
    package: &str,
    kind: DependencyKind,
    rename: Option<&str>,
    split_targets: bool,
) -> (BTreeSet<String>, Vec<(String, BTreeSet<String>)>) {
    let section = match kind {
        DependencyKind::Normal => "dependencies",
        DependencyKind::Dev => "dev-dependencies",
        DependencyKind::Build => "build-dependencies",
    };
    let targets = manifest
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(toml::Table::iter)
        .filter_map(|(cfg, value)| value.as_table().map(|table| (cfg, table)));
    let matching = |scope: &toml::Table| {
        scope
            .get(section)
            .and_then(toml::Value::as_table)
            .into_iter()
            .flat_map(toml::Table::iter)
            .filter(|(key, spec)| {
                rename == Some(key.as_str())
                    || spec
                        .get("package")
                        .and_then(toml::Value::as_str)
                        .unwrap_or(key)
                        == package
            })
            .map(|(key, _)| key.clone())
            .collect::<BTreeSet<_>>()
    };
    let mut plain = matching(manifest);
    let mut conditional = Vec::new();
    for (cfg, scope) in targets {
        let keys = matching(scope);
        if split_targets {
            let filtered: BTreeSet<String> = keys
                .into_iter()
                .filter(|key| !plain.contains(key))
                .collect();
            if !filtered.is_empty() {
                conditional.push((cfg.clone(), filtered));
            }
        } else {
            plain.extend(keys);
        }
    }
    (plain, conditional)
}

fn forwarded_features(
    manifest: &toml::Table,
    enabled: &BTreeSet<String>,
    keys: &BTreeSet<String>,
) -> Vec<String> {
    forwarded_feature_pairs(manifest, enabled, keys)
        .into_iter()
        .map(|(_, feature)| feature)
        .collect()
}

fn forwarded_feature_pairs(
    manifest: &toml::Table,
    enabled: &BTreeSet<String>,
    keys: &BTreeSet<String>,
) -> Vec<(String, String)> {
    manifest
        .get("features")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flatten()
        .filter(|(name, _)| enabled.contains(*name))
        .filter_map(|(_, members)| members.as_array())
        .flatten()
        .filter_map(toml::Value::as_str)
        .filter_map(|member| member.split_once('/'))
        .filter(|(name, _)| keys.contains(name.trim_end_matches('?')))
        .map(|(name, feature)| (name.trim_end_matches('?').to_owned(), feature.to_owned()))
        .collect()
}
