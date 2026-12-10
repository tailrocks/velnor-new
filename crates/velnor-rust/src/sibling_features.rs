// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_model::{DependencyKind, RepoPath, RepoView, RustMetadata, RustPackage};

use crate::error::{DetectError, Reason};
use crate::harness::enabled_features;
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
    let package_manifest = manifests.get(&package.manifest);
    let mut requested: BTreeMap<&RepoPath, BTreeSet<String>> = BTreeMap::new();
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
                    );
                    if let Some(rename) = &dependency.rename {
                        if !conditional.contains(rename) {
                            plain.insert(rename.clone());
                        }
                    }
                    if plain.is_empty() && conditional.is_empty() {
                        plain.insert(dependency.name.to_string());
                    }
                    wanted.extend(forwarded_features(parsed, enabled, &plain));
                    validate_conditional_forwards(
                        parsed,
                        enabled,
                        &conditional,
                        package_manifest,
                        &package.manifest,
                        target == &package.manifest,
                    )?;
                }
                let slot = requested.entry(target).or_default();
                for feature in wanted {
                    changed |= slot.insert(feature);
                }
            }
        }
        if !changed {
            break;
        }
    }
    Ok(requested
        .remove(&package.manifest)
        .unwrap_or_default()
        .into_iter()
        .collect())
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

fn validate_conditional_forwards(
    manifest: &toml::Table,
    enabled: &BTreeSet<String>,
    conditional: &BTreeSet<String>,
    package_manifest: Option<&toml::Table>,
    package_path: &RepoPath,
    is_target: bool,
) -> Result<(), DetectError> {
    if is_target {
        for (dependency, feature) in forwarded_feature_pairs(manifest, enabled, conditional) {
            if gated_harness_requires(package_manifest, &feature) {
                return Err(DetectError::invalid(
                    package_path,
                    Reason::FeatureForwardedThroughTargetTable {
                        dependency,
                        feature,
                    },
                ));
            }
        }
    }
    Ok(())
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
) -> (BTreeSet<String>, BTreeSet<String>) {
    let section = match kind {
        DependencyKind::Normal => "dependencies",
        DependencyKind::Dev => "dev-dependencies",
        DependencyKind::Build => "build-dependencies",
    };
    let targets = manifest
        .get("target")
        .and_then(toml::Value::as_table)
        .into_iter()
        .flat_map(toml::Table::values)
        .filter_map(toml::Value::as_table);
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
    let plain = matching(manifest);
    let conditional = targets
        .flat_map(matching)
        .filter(|key| !plain.contains(key))
        .collect();
    (plain, conditional)
}

fn gated_harness_requires(manifest: Option<&toml::Table>, feature: &str) -> bool {
    let Some(manifest) = manifest else {
        return false;
    };
    ["bin", "example", "bench", "test"]
        .iter()
        .flat_map(|section| {
            manifest
                .get(*section)
                .and_then(toml::Value::as_array)
                .into_iter()
                .flatten()
        })
        .chain(manifest.get("lib"))
        .any(|target| {
            target.get("harness").and_then(toml::Value::as_bool) == Some(false)
                && target
                    .get("required-features")
                    .and_then(toml::Value::as_array)
                    .is_some_and(|features| {
                        features.iter().any(|item| item.as_str() == Some(feature))
                    })
        })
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
