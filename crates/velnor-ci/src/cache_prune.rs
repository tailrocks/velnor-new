// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::path::Path;

use crate::cargo_artifacts::{CargoArtifact, CargoTarget};
use crate::cargo_package::PackageIdentity;
use crate::telemetry::Invocation;

mod category;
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

fn keep_binary_metadata(artifact: &CargoArtifact, invocation: &Invocation) -> bool {
    let Some(package) = PackageIdentity::parse(&artifact.package_id) else {
        return false;
    };
    let Some(provenance) = invocation.provenance.as_ref() else {
        return false;
    };
    let root = Path::new(&invocation.root);
    let manifest = Path::new(&artifact.manifest_path);
    let Ok(manifest) = manifest.canonicalize() else {
        return false;
    };
    let selected = package_argument(&invocation.argv);
    let selected_matches = if crate::provenance::workspace_clippy(&invocation.argv) {
        workspace_binary(root, artifact, &manifest, &package)
            && provenance.binary_manifests.iter().any(|path| {
                root.join(path)
                    .canonicalize()
                    .is_ok_and(|candidate| candidate == manifest)
            })
    } else {
        selected.is_some_and(|name| {
            package.name == name
                && selected_manifest(root, name).is_some_and(|candidate| candidate == manifest)
        })
    };
    if !selected_matches
        || !provenance.manifests.iter().any(|(path, _)| {
            root.join(path)
                .canonicalize()
                .is_ok_and(|candidate| candidate == manifest)
        })
    {
        return false;
    }
    is_path_source(&artifact.package_id)
        && artifact.target.kind.iter().any(|kind| kind == "bin")
        && !artifact.profile.test
        && !artifact.filenames.is_empty()
        && artifact.filenames.iter().all(|name| {
            matches!(
                Path::new(name)
                    .extension()
                    .and_then(|extension| extension.to_str()),
                Some("rmeta" | "d")
            )
        })
        && provenance.revalidate(root, &invocation.argv, &invocation.execution)
}

fn workspace_binary(
    root: &Path,
    artifact: &CargoArtifact,
    manifest: &Path,
    identity: &PackageIdentity<'_>,
) -> bool {
    if artifact.target.kind != ["bin"] || artifact.target.crate_types != ["bin"] {
        return false;
    }
    let Some(source) = identity
        .source
        .and_then(|source| source.strip_prefix("path+file://"))
    else {
        return false;
    };
    if !Path::new(source)
        .canonicalize()
        .is_ok_and(|source| manifest.parent() == Some(source.as_path()))
    {
        return false;
    }
    let Ok(checkout) = velnor_gen::io::read_recorded_checkout(root) else {
        return false;
    };
    let Some(metadata) = checkout
        .view
        .rust_metadata
        .get(&velnor_model::RepoPath::from_static("Cargo.toml"))
    else {
        return false;
    };
    let mut members = metadata.members.iter().filter(|member| {
        member.name.as_str() == identity.name
            && member.version.as_deref() == Some(identity.version)
            && root
                .join(member.manifest.as_str())
                .canonicalize()
                .is_ok_and(|path| path == manifest)
    });
    let Some(member) = members.next() else {
        return false;
    };
    if members.next().is_some() {
        return false;
    }
    let mut targets = member.targets.iter().filter(|target| {
        target.name.as_str() == artifact.target.name
            && target.kinds.contains(&velnor_model::TargetKind::Bin)
            && target.source.as_ref().is_some_and(|source| {
                root.join(source.as_str())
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

fn selected_manifest(root: &Path, name: &str) -> Option<std::path::PathBuf> {
    let checkout = velnor_gen::io::read_recorded_checkout(root).ok()?;
    let metadata = checkout.view.rust_metadata.values().next()?;
    let mut packages = metadata
        .members
        .iter()
        .filter(|package| package.name.as_str() == name);
    let package = packages.next()?;
    packages
        .next()
        .is_none()
        .then(|| root.join(package.manifest.as_str()).canonicalize().ok())
        .flatten()
}

fn package_argument(argv: &[String]) -> Option<&str> {
    let mut arguments = argv
        .iter()
        .skip(1)
        .take_while(|value| value.as_str() != "--");
    while let Some(value) = arguments.next() {
        if let Some(package) = value
            .strip_prefix("--package=")
            .or_else(|| value.strip_prefix("-p="))
        {
            return Some(package);
        }
        if value == "--package" || value == "-p" {
            return arguments.next().map(String::as_str);
        }
    }
    None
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
                .filter(|artifact| keep_binary_metadata(artifact, invocation))
                .map(|artifact| artifact.package_id.as_str())
                .collect();
            let script_ids: BTreeSet<&str> = kept_path_ids.union(&binary_ids).copied().collect();
            for artifact in invocation.artifacts.iter().filter(|artifact| {
                !is_path_source(&artifact.package_id)
                    && PackageIdentity::parse(&artifact.package_id).is_some()
                    || kept_path_ids.contains(artifact.package_id.as_str())
                    || (binary_ids.contains(artifact.package_id.as_str())
                        && keep_binary_metadata(artifact, invocation))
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
