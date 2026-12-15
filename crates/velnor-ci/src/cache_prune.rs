// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::path::Path;

use crate::cargo_artifacts::{CargoArtifact, CargoTarget};
use crate::cargo_package::PackageIdentity;
use crate::telemetry::Invocation;

mod category;
mod dep_info;
mod file_url;
pub use category::Category;

const HASH_LENGTH: usize = 16;

/// Whether `text` is a unit hash on its own: the name of a unit directory in the layout of
/// Cargo 1.100, `build/<package>/<hash>`.
#[must_use]
pub fn is_hash(text: &str) -> bool {
    text.len() == HASH_LENGTH && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The hash cargo puts after a `-` in the name of a unit's file or directory, such as
/// `libserde-0123456789abcdef.rlib`, `build/serde-0123456789abcdef` or
/// `serde-0123456789abcdef.serde.0123456789abcdef-cgu.0.rcgu.o`: the first 16 lower-case
/// hexadecimal digits that follow a `-` and end the name or are followed by a `.`.
#[must_use]
pub fn unit_hash(name: &str) -> Option<&str> {
    let file = Path::new(name).file_name()?.to_str()?;
    if is_hash(file) {
        return Some(file);
    }
    file.match_indices('-').find_map(|(dash, _)| {
        let rest = &file[dash + 1..];
        let hash = rest.get(..HASH_LENGTH)?;
        let tail = &rest[HASH_LENGTH..];
        (hash.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
            && (tail.is_empty() || tail.starts_with('.')))
        .then_some(hash)
    })
}

/// The unit an artifact file belongs to: the hash in its own name, or else in the name of the
/// directory holding it, which is where cargo puts a build script's `build-script-build`, or in
/// the name of the unit directory above `out` (Cargo 1.100).
#[must_use]
pub fn artifact_hash(file: &str) -> Option<&str> {
    let parent = Path::new(file).parent()?;
    unit_hash(file)
        .or_else(|| unit_hash(parent.to_str()?))
        .or_else(|| unit_hash(parent.parent()?.to_str()?).filter(|_| parent.ends_with("out")))
}

/// Whether `entry` of `deps` is an executable (a test, bench or binary) rather than a library.
#[must_use]
pub fn is_executable(name: &str) -> bool {
    match Path::new(name).extension().and_then(|e| e.to_str()) {
        None | Some("exe" | "pdb" | "dSYM") => true,
        Some(_) => false,
    }
}

/// Dependency units a run compiled, checked or reused, by the hash in their file names.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UsedUnits {
    hashes: BTreeSet<String>,
}

fn is_path_source(package_id: &str) -> bool {
    PackageIdentity::parse(package_id)
        .and_then(|package| package.source)
        .is_some_and(|source| source.starts_with("path+"))
}

fn is_custom_build(target: &CargoTarget) -> bool {
    target.kind.iter().any(|kind| kind == "custom-build")
}

fn outside_path_names(artifacts: &[CargoArtifact]) -> BTreeSet<String> {
    artifacts
        .iter()
        .filter(|artifact| is_path_source(&artifact.package_id))
        .filter(|artifact| !manifest_in_checkout(&artifact.manifest_path))
        .filter_map(|artifact| {
            PackageIdentity::parse(&artifact.package_id).map(|p| p.name.to_owned())
        })
        .collect()
}

fn closure_touches_outside(
    root: &str,
    compilations: &[crate::telemetry::Compilation],
    outside: &BTreeSet<String>,
) -> bool {
    let mut pending = vec![root.to_owned()];
    let mut seen = BTreeSet::new();
    while let Some(name) = pending.pop() {
        if !seen.insert(name.clone()) {
            continue;
        }
        if outside.contains(&name) {
            return true;
        }
        for compilation in compilations
            .iter()
            .filter(|compilation| compilation.package == name)
        {
            pending.extend(compilation.dependencies.iter().cloned());
        }
    }
    false
}

fn keep_library(
    artifact: &CargoArtifact,
    compilations: &[crate::telemetry::Compilation],
    outside: &BTreeSet<String>,
) -> bool {
    let Some(package) = PackageIdentity::parse(&artifact.package_id) else {
        return false;
    };
    is_path_source(&artifact.package_id)
        && library_target(&artifact.target)
        && manifest_in_checkout(&artifact.manifest_path)
        && !closure_touches_outside(package.name, compilations, outside)
}

fn keep_binary_metadata(
    artifact: &CargoArtifact,
    invocation: &Invocation,
    checkout: &velnor_gen::io::Checkout,
    metadata: &velnor_model::RustMetadata,
    script_ids: &BTreeSet<&str>,
) -> bool {
    let Some(package) = PackageIdentity::parse(&artifact.package_id) else {
        return false;
    };
    let Some(proof) = invocation.provenance.as_ref() else {
        return false;
    };
    let clippy = invocation
        .argv
        .first()
        .and_then(|program| Path::new(program).file_name())
        .is_some_and(|name| name == "cargo-clippy");
    let Some(source) = package
        .source
        .and_then(|source| source.strip_prefix("path+file://"))
    else {
        return false;
    };
    let Ok(manifest) = Path::new(&artifact.manifest_path).canonicalize() else {
        return false;
    };
    if artifact.target.kind != ["bin"]
        || artifact.target.crate_types != ["bin"]
        || file_url::decoded_path(source)
            .and_then(|source| source.canonicalize().ok())
            .is_none_or(|source| manifest.parent() != Some(source.as_path()))
        || !proof.binary_manifests.iter().any(|path| {
            checkout
                .root
                .join(path)
                .canonicalize()
                .is_ok_and(|path| path == manifest)
        })
        || !artifact.filenames.iter().any(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|ext| ext == "rmeta")
                && artifact_hash(name).is_some()
        })
        || !artifact.filenames.iter().all(|name| {
            matches!(
                Path::new(name).extension().and_then(|ext| ext.to_str()),
                Some("rmeta" | "d")
            )
        })
        || script_ids.contains(artifact.package_id.as_str())
        || !dep_info::is_public(artifact, clippy)
    {
        return false;
    }
    let mut members = metadata.members.iter().filter(|member| {
        member.name.as_str() == package.name
            && member.version.as_deref() == Some(package.version)
            && checkout
                .root
                .join(member.manifest.as_str())
                .canonicalize()
                .is_ok_and(|path| path == manifest)
    });
    let Some(member) = members.next() else {
        return false;
    };
    if members.next().is_some()
        || member.targets.iter().any(|target| {
            target
                .kinds
                .contains(&velnor_model::TargetKind::BuildScript)
        })
    {
        return false;
    }
    let mut targets = member.targets.iter().filter(|target| {
        target.name.as_str() == artifact.target.name
            && target.kinds.contains(&velnor_model::TargetKind::Bin)
            && target.source.as_ref().is_some_and(|source| {
                checkout
                    .root
                    .join(source.as_str())
                    .canonicalize()
                    .is_ok_and(|expected| {
                        Path::new(&artifact.target.src_path)
                            .canonicalize()
                            .is_ok_and(|actual| actual == expected)
                    })
            })
    });
    targets.next().is_some() && targets.next().is_none()
}

fn keep_build_script(package_id: &str, kept_path_ids: &BTreeSet<&str>) -> bool {
    match PackageIdentity::parse(package_id) {
        None => false,
        Some(package)
            if package
                .source
                .is_some_and(|source| source.starts_with("path+")) =>
        {
            kept_path_ids.contains(package_id)
        }
        Some(_) => true,
    }
}

fn library_target(target: &CargoTarget) -> bool {
    const KINDS: &[&str] = &["lib", "rlib", "dylib", "cdylib", "staticlib", "proc-macro"];
    target
        .kind
        .iter()
        .chain(target.crate_types.iter())
        .any(|kind| KINDS.contains(&kind.as_str()))
}

fn manifest_in_checkout(manifest: &str) -> bool {
    let path = Path::new(manifest);
    if manifest.is_empty() || path.components().next() == Some(std::path::Component::ParentDir) {
        return false;
    }
    if path.is_relative() {
        return true;
    }
    let Ok(root) = std::env::current_dir().and_then(|dir| dir.canonicalize()) else {
        return false;
    };
    path.canonicalize()
        .is_ok_and(|canonical| canonical.starts_with(root))
}

fn captured(invocations: &[Invocation]) -> bool {
    !invocations.is_empty()
        && invocations
            .iter()
            .all(|invocation| invocation.capture_complete && invocation.rejected == 0)
        && invocations
            .iter()
            .any(|invocation| !invocation.artifacts.is_empty())
}

#[must_use]
pub fn executed_runs(invocations: &[Invocation]) -> Option<BTreeSet<String>> {
    captured(invocations).then(|| {
        invocations
            .iter()
            .flat_map(|invocation| &invocation.build_scripts)
            .filter_map(|script| {
                let run = Path::new(&script.out_dir).parent()?.to_str()?;
                unit_hash(run).map(str::to_owned)
            })
            .collect()
    })
}

impl UsedUnits {
    /// `None` unless every Cargo invocation of the job was captured completely and at least
    /// one unit was seen: a partial record would drop units the job did use.
    #[must_use]
    pub fn from_invocations(invocations: &[Invocation]) -> Option<Self> {
        if !captured(invocations) {
            return None;
        }
        let mut used = Self::default();
        let checkout = std::sync::OnceLock::new();
        for invocation in invocations {
            let outside = outside_path_names(&invocation.artifacts);
            let kept_path_ids: BTreeSet<&str> = invocation
                .artifacts
                .iter()
                .filter(|artifact| keep_library(artifact, &invocation.compilations, &outside))
                .map(|artifact| artifact.package_id.as_str())
                .collect();
            let script_ids: BTreeSet<&str> = invocation
                .artifacts
                .iter()
                .filter(|artifact| is_custom_build(&artifact.target))
                .map(|artifact| artifact.package_id.as_str())
                .chain(
                    invocation
                        .build_scripts
                        .iter()
                        .map(|script| script.package_id.as_str()),
                )
                .collect();
            let binary_artifacts: Vec<&CargoArtifact> = invocation
                .provenance
                .as_ref()
                .and_then(|proof| {
                    if !invocation.artifacts.iter().any(|artifact| {
                        is_path_source(&artifact.package_id)
                            && artifact.target.kind == ["bin"]
                            && !artifact.profile.test
                    }) {
                        return None;
                    }
                    let checkout = checkout
                        .get_or_init(|| {
                            std::env::current_dir()
                                .ok()
                                .and_then(|root| velnor_gen::io::read_recorded_checkout(&root).ok())
                        })
                        .as_ref()?;
                    let metadata = crate::provenance::verified_workspace(
                        proof,
                        checkout,
                        &invocation.argv,
                        &invocation.execution,
                        Path::new(&invocation.root),
                    )?;
                    Some(
                        invocation
                            .artifacts
                            .iter()
                            .filter(|artifact| {
                                keep_binary_metadata(
                                    artifact,
                                    invocation,
                                    checkout,
                                    metadata,
                                    &script_ids,
                                )
                            })
                            .collect(),
                    )
                })
                .unwrap_or_default();
            for artifact in invocation
                .artifacts
                .iter()
                .filter(|artifact| {
                    (!is_path_source(&artifact.package_id)
                        && PackageIdentity::parse(&artifact.package_id).is_some())
                        || kept_path_ids.contains(artifact.package_id.as_str())
                })
                .chain(binary_artifacts)
            {
                used.insert_all(artifact.filenames.iter().map(String::as_str));
            }
            for script in invocation
                .build_scripts
                .iter()
                .filter(|script| keep_build_script(&script.package_id, &kept_path_ids))
            {
                let run = Path::new(&script.out_dir).parent();
                used.insert_all(run.and_then(Path::to_str));
            }
        }
        Some(used)
    }

    fn insert_all<'a>(&mut self, names: impl IntoIterator<Item = &'a str>) {
        for name in names {
            if let Some(hash) = artifact_hash(name) {
                self.hashes.insert(hash.to_owned());
            }
        }
    }

    /// A unit's file or directory that this run did not use. Names without a unit hash are
    /// not units and are never reported unused.
    #[must_use]
    pub fn unused(&self, name: &str) -> bool {
        unit_hash(name).is_some_and(|hash| !self.hashes.contains(hash))
    }
}
