// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_model::{
    DependencyKind, LocalPatch, LocalPatches, MemberDependency, PackageName, RepoPath, RepoView,
    RustCiConfig, RustMember, RustMetadata, RustPackage, RustRoot,
};

use crate::config::excluded;
use crate::error::DetectError;
use crate::harness::custom_harnesses;
use crate::target_dir::target_dir;
use crate::toml_file::table;
use crate::weaken::{is_manifest, is_nextest_config};

mod patch;
pub(crate) use patch::{effective_configs, patch_files, resolve, within};
use patch::{patches, rustdocflags_list};

pub(crate) const CARGO_LOCK: RepoPath = RepoPath::from_static("Cargo.lock");
const NEXTEST_CONFIG: RepoPath = RepoPath::from_static(".config/nextest.toml");

type Candidate<'a> = (&'a RepoPath, &'a RustMetadata);
pub(crate) type Targets = BTreeMap<PackageName, BTreeSet<RepoPath>>;

pub(crate) struct RootDiscovery {
    pub(crate) roots: Vec<RustRoot>,
    pub(crate) targets: Targets,
    pub(crate) local_patches: BTreeMap<RepoPath, LocalPatches>,
}

pub(crate) fn rust_roots(
    view: &RepoView,
    config: &RustCiConfig,
    patch_consumers_enabled: bool,
) -> Result<RootDiscovery, DetectError> {
    let candidates: Vec<Candidate<'_>> = view
        .rust_metadata
        .iter()
        .filter(|(manifest, metadata)| !metadata.members.is_empty() && !excluded(config, manifest))
        .collect();
    if candidates.is_empty() {
        return Ok(RootDiscovery {
            roots: Vec::new(),
            targets: BTreeMap::new(),
            local_patches: BTreeMap::new(),
        });
    }
    let owner: BTreeMap<&RepoPath, &RepoPath> = candidates
        .iter()
        .flat_map(|(root, metadata)| metadata.members.iter().map(|m| (&m.manifest, *root)))
        .collect();
    let mut named: Targets = BTreeMap::new();
    for package in candidates
        .iter()
        .flat_map(|(_, metadata)| &metadata.members)
    {
        named
            .entry(package.name.clone())
            .or_default()
            .insert(package.manifest.clone());
    }
    let mut every = named.clone();
    let mut local_patches = BTreeMap::new();
    let roots = candidates
        .iter()
        .map(|(manifest, metadata)| {
            let lockfile = manifest.sibling(&CARGO_LOCK);
            let mut targets = named.clone();
            let mut patch_targets = BTreeMap::new();
            for (file, bytes, base) in patch_files(view, manifest) {
                if file != *manifest {
                    rustdocflags_list(bytes, file)?;
                }
                for (name, target) in patches(bytes, file, base.as_ref())? {
                    every
                        .entry(name.clone())
                        .or_default()
                        .insert(target.clone());
                    targets
                        .entry(name.clone())
                        .or_default()
                        .insert(target.clone());
                    patch_targets.insert(target, name);
                }
            }
            if !view.tracked_paths.contains(&lockfile)
                && (!patch_consumers_enabled || patch_targets.is_empty())
            {
                return Err(DetectError::MissingLockfile {
                    path: lockfile,
                    manifest: (*manifest).clone(),
                });
            }
            if patch_consumers_enabled && !patch_targets.is_empty() {
                let lock = view
                    .files
                    .get(&lockfile)
                    .and_then(|bytes| std::str::from_utf8(bytes).ok())
                    .and_then(|text| crate::cargo_lock::CargoLock::parse(text).ok());
                let targets = patch_targets
                    .into_iter()
                    .map(|(manifest, name)| {
                        let target = BTreeMap::from([(manifest.clone(), name.clone())]);
                        let possible_consumers = lock.as_ref().and_then(|lock| {
                            crate::cargo_lock::possible_patch_consumers(metadata, &target, lock)
                        });
                        (
                            manifest,
                            LocalPatch {
                                name,
                                possible_consumers,
                            },
                        )
                    })
                    .collect();
                local_patches.insert((*manifest).clone(), LocalPatches { targets });
            }
            root(manifest, metadata, &owner, &targets, view)
        })
        .collect::<Result<_, _>>()?;
    Ok(RootDiscovery {
        roots,
        targets: every,
        local_patches,
    })
}

fn root(
    manifest: &RepoPath,
    metadata: &RustMetadata,
    owner: &BTreeMap<&RepoPath, &RepoPath>,
    targets: &Targets,
    view: &RepoView,
) -> Result<RustRoot, DetectError> {
    let depends_on: BTreeSet<RepoPath> = metadata
        .members
        .iter()
        .flat_map(|package| &package.dependencies)
        .filter_map(|dependency| owner.get(dependency.manifest.as_ref()?))
        .filter(|root| **root != manifest)
        .map(|root| (*root).clone())
        .collect();
    let member_manifests: BTreeSet<&RepoPath> = metadata
        .members
        .iter()
        .map(|package| &package.manifest)
        .collect();
    let external_dependencies: BTreeSet<PackageName> = metadata
        .members
        .iter()
        .flat_map(|package| &package.dependencies)
        .filter(|dependency| dependency.kind != DependencyKind::Dev)
        .filter(|dependency| match &dependency.manifest {
            Some(manifest) => !member_manifests.contains(manifest),
            None => true,
        })
        .map(|dependency| dependency.name.clone())
        .collect();
    let mut members: Vec<RustMember> = metadata
        .members
        .iter()
        .map(|package| member(package, targets, view))
        .collect::<Result<_, _>>()?;
    members.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(RustRoot {
        manifest: manifest.clone(),
        target_dir: target_dir(view, manifest)?,
        nextest_ci_profile: nextest_ci_profile(view, manifest),
        nextest_ci_default_filter: nextest_ci_default_filter(view, manifest),
        members,
        depends_on: depends_on.into_iter().collect(),
        external_dependencies: external_dependencies.into_iter().collect(),
    })
}

fn nextest_ci_profile(view: &RepoView, manifest: &RepoPath) -> bool {
    view.files
        .get(&manifest.sibling(&NEXTEST_CONFIG))
        .and_then(|bytes| table(bytes).ok())
        .is_some_and(|config| {
            config
                .get("profile")
                .and_then(|profiles| profiles.get("ci"))
                .is_some()
        })
}

/// True when `[profile.ci]` declares a `default-filter`, directly or through the
/// `inherits` chain it reaches. The test step then honors it instead of passing
/// `--ignore-default-filter` (V7).
fn nextest_ci_default_filter(view: &RepoView, manifest: &RepoPath) -> bool {
    let Some(config) = view
        .files
        .get(&manifest.sibling(&NEXTEST_CONFIG))
        .and_then(|bytes| table(bytes).ok())
    else {
        return false;
    };
    let Some(profiles) = config.get("profile").and_then(toml::Value::as_table) else {
        return false;
    };
    let mut name = "ci";
    let mut seen: Vec<&str> = Vec::new();
    while !seen.contains(&name) {
        seen.push(name);
        let Some(profile) = profiles.get(name).and_then(toml::Value::as_table) else {
            return false;
        };
        if profile.contains_key("default-filter") {
            return true;
        }
        name = profile
            .get("inherits")
            .and_then(toml::Value::as_str)
            .unwrap_or("default");
    }
    false
}

const CARGO_CONFIGS: &[&str] = &[".cargo/config.toml", ".cargo/config"];

pub(crate) fn is_cargo_config(path: &RepoPath) -> bool {
    CARGO_CONFIGS.iter().any(|name| {
        path.as_str() == *name
            || path
                .as_str()
                .strip_suffix(name)
                .is_some_and(|rest| rest.ends_with('/'))
    })
}

fn member(
    package: &RustPackage,
    targets: &Targets,
    view: &RepoView,
) -> Result<RustMember, DetectError> {
    Ok(RustMember {
        name: package.name.clone(),
        version: package.version.clone(),
        manifest: package.manifest.clone(),
        directory: package.manifest.parent(),
        dependencies: package
            .dependencies
            .iter()
            .flat_map(|dependency| {
                let manifests: BTreeSet<RepoPath> = match &dependency.manifest {
                    Some(manifest) => BTreeSet::from([manifest.clone()]),
                    None => targets.get(&dependency.name).cloned().unwrap_or_default(),
                };
                manifests.into_iter().map(|manifest| MemberDependency {
                    name: dependency.name.clone(),
                    kind: dependency.kind,
                    platform: dependency.platform.clone(),
                    optional: dependency.optional,
                    manifest,
                })
            })
            .collect(),
        targets: package.targets.clone(),
        custom_harnesses: custom_harnesses(view, package)?,
        features: package.features.clone(),
    })
}

pub(crate) fn is_cargo_lock(path: &RepoPath) -> bool {
    path.as_str().rsplit('/').next() == Some(CARGO_LOCK.as_str())
}

pub(crate) fn reaches_a_check(file: &RepoPath, roots: &[RustRoot]) -> bool {
    if is_manifest(file) {
        return roots.iter().any(|root| {
            root.manifest == *file || root.members.iter().any(|member| member.manifest == *file)
        });
    }
    if is_cargo_config(file) {
        let folder = config_folder(file, ".cargo/");
        return roots.iter().any(|root| {
            let own = root_folder(root);
            folder.is_empty() || own == folder || own.starts_with(&format!("{folder}/"))
        });
    }
    if is_nextest_config(file) {
        let folder = config_folder(file, ".config/nextest.toml");
        return roots.iter().any(|root| root_folder(root) == folder);
    }
    true
}

fn root_folder(root: &RustRoot) -> String {
    root.manifest
        .parent()
        .map_or_default(|parent| parent.to_string())
}

fn config_folder(file: &RepoPath, marker: &str) -> String {
    let text = file.as_str();
    text.rfind(marker)
        .map_or_default(|at| text[..at].trim_end_matches('/'))
        .to_owned()
}
