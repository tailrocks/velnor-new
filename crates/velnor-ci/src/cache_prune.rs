// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::path::Path;

use crate::cargo_artifacts::{CargoArtifact, CargoTarget};
use crate::cargo_package::PackageIdentity;
use crate::telemetry::Invocation;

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
    compilations: &[crate::telemetry::Compilation],
    outside: &BTreeSet<String>,
) -> bool {
    let Some(package) = PackageIdentity::parse(&artifact.package_id) else {
        return false;
    };
    let extensions: Vec<_> = artifact
        .filenames
        .iter()
        .map(|name| {
            Path::new(name)
                .extension()
                .and_then(|extension| extension.to_str())
        })
        .collect();
    is_path_source(&artifact.package_id)
        && manifest_in_checkout(&artifact.manifest_path)
        && !closure_touches_outside(package.name, compilations, outside)
        && artifact.target.kind.iter().any(|kind| kind == "bin")
        && !artifact.profile.test
        && !artifact.filenames.is_empty()
        && extensions.contains(&Some("rmeta"))
        && extensions
            .iter()
            .all(|extension| matches!(extension, Some("rmeta" | "d")))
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

impl UsedUnits {
    /// `None` unless every Cargo invocation of the job was captured completely and at least
    /// one unit was seen: a partial record would drop units the job did use.
    #[must_use]
    pub fn from_invocations(invocations: &[Invocation]) -> Option<Self> {
        if invocations.is_empty()
            || invocations
                .iter()
                .any(|invocation| !invocation.capture_complete || invocation.rejected > 0)
            || invocations
                .iter()
                .all(|invocation| invocation.artifacts.is_empty())
        {
            return None;
        }
        let mut used = Self::default();
        for invocation in invocations {
            let outside = outside_path_names(&invocation.artifacts);
            let kept_path_ids: BTreeSet<&str> = invocation
                .artifacts
                .iter()
                .filter(|artifact| keep_library(artifact, &invocation.compilations, &outside))
                .map(|artifact| artifact.package_id.as_str())
                .collect();
            let binary_ids: BTreeSet<&str> = invocation
                .artifacts
                .iter()
                .filter(|artifact| {
                    keep_binary_metadata(artifact, &invocation.compilations, &outside)
                })
                .map(|artifact| artifact.package_id.as_str())
                .collect();
            let script_ids: BTreeSet<&str> = kept_path_ids.union(&binary_ids).copied().collect();
            for artifact in invocation.artifacts.iter().filter(|artifact| {
                !is_path_source(&artifact.package_id)
                    && PackageIdentity::parse(&artifact.package_id).is_some()
                    || kept_path_ids.contains(artifact.package_id.as_str())
                    || keep_binary_metadata(artifact, &invocation.compilations, &outside)
                    || (is_path_source(&artifact.package_id)
                        && is_custom_build(&artifact.target)
                        && script_ids.contains(artifact.package_id.as_str()))
            }) {
                used.insert_all(artifact.filenames.iter().map(String::as_str));
            }
            for script in invocation
                .build_scripts
                .iter()
                .filter(|script| keep_build_script(&script.package_id, &script_ids))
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

/// Bytes a prune removed, by what they were.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Dependencies,
    Fingerprints,
    BuildScripts,
    Executables,
    Documentation,
    Scratch,
}

impl Category {
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Dependencies => "unused or workspace artifacts",
            Self::Fingerprints => "fingerprints",
            Self::BuildScripts => "build script outputs",
            Self::Executables => "executables and workspace outputs",
            Self::Documentation => "documentation",
            Self::Scratch => "nextest and temporary files",
        }
    }
}
