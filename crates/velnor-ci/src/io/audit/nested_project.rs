// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use velnor_model::{InputKey, InputOwner, RepoPath};

use super::Audit;
use crate::error::CiError;

#[derive(Deserialize)]
struct Metadata {
    packages: Vec<Package>,
}

#[derive(Deserialize)]
struct Package {
    name: String,
    source: Option<String>,
    manifest_path: PathBuf,
    targets: Vec<Target>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
}

struct PathPackage {
    name: String,
    directory: Option<RepoPath>,
    build_script: bool,
}

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Audit<'_> {
    pub(super) fn credit_nested_project(
        &mut self,
        index: usize,
        root: &Path,
    ) -> Result<(), CiError> {
        let manifest = self.workspace_manifests[index].clone();
        if !self.nested_credited.insert(index) {
            return Ok(());
        }
        let packages = path_packages(self.repository, &manifest, root)?;
        if let Some(package) = packages.iter().find(|package| package.build_script) {
            return Err(CiError::new(format!(
                "{} is a path package with a build script (in the Cargo root {manifest}), so the inputs of the declared nested target directory {} cannot be proven from tracked files; the project is uncacheable until the build script is removed or the nested target directory is no longer declared",
                package.name,
                root.display()
            )));
        }
        let mut directories: Vec<Option<RepoPath>> = vec![manifest.parent()];
        directories.extend(packages.into_iter().map(|package| package.directory));
        let members = self.owners.workspace_members(&manifest).to_vec();
        for path in self.tracked.iter().filter(|path| {
            directories
                .iter()
                .any(|directory| lies_under(directory.as_ref(), path))
        }) {
            for member in &members {
                if member.directory().is_none() || !lies_under(member.directory(), path) {
                    self.found
                        .entry(InputKey::Path(path.clone()))
                        .or_default()
                        .insert(InputOwner::at(
                            member.name().clone(),
                            member.manifest().clone(),
                        ));
                }
            }
        }
        Ok(())
    }
}

fn lies_under(directory: Option<&RepoPath>, path: &RepoPath) -> bool {
    directory.is_none_or(|directory| {
        path.as_str()
            .strip_prefix(directory.as_str())
            .is_some_and(|rest| rest.starts_with('/'))
    })
}

fn uncacheable(manifest: &RepoPath, root: &Path, why: &str) -> CiError {
    CiError::new(format!(
        "cannot list the path dependencies of {manifest} from tracked files for the declared nested target directory {}: {why}; the project is uncacheable",
        root.display()
    ))
}

fn path_packages(
    repository: &Path,
    manifest: &RepoPath,
    root: &Path,
) -> Result<Vec<PathPackage>, CiError> {
    let scratch = Scratch(scratch_directory()?);
    let prefix = format!("--prefix={}/", scratch.0.display());
    let checkout = Command::new("git")
        .current_dir(repository)
        .args(["checkout-index", "--all", "-q", &prefix])
        .output()
        .map_err(|error| uncacheable(manifest, root, &format!("git did not start: {error}")))?;
    if !checkout.status.success() {
        return Err(uncacheable(
            manifest,
            root,
            &String::from_utf8_lossy(&checkout.stderr),
        ));
    }
    let mut command = Command::new("cargo");
    command
        .current_dir(&scratch.0)
        .args(["metadata", "--format-version=1", "--offline", "--locked"])
        .arg("--manifest-path")
        .arg(scratch.0.join(manifest.as_str()));
    crate::cargo_run::leave_cargo_run(&mut command);
    let output = command
        .output()
        .map_err(|error| uncacheable(manifest, root, &format!("cargo did not start: {error}")))?;
    if !output.status.success() {
        return Err(uncacheable(
            manifest,
            root,
            &format!(
                "cargo metadata --offline --locked failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    let metadata: Metadata = serde_json::from_slice(&output.stdout)
        .map_err(|error| uncacheable(manifest, root, &error.to_string()))?;
    let base = scratch.0.clone();
    let mut found = Vec::new();
    for package in metadata.packages.into_iter().filter(|p| p.source.is_none()) {
        let directory = package
            .manifest_path
            .parent()
            .and_then(|directory| directory.strip_prefix(&base).ok())
            .and_then(|relative| relative.to_str())
            .ok_or_else(|| {
                uncacheable(
                    manifest,
                    root,
                    &format!(
                        "the path package {} lies outside the repository",
                        package.name
                    ),
                )
            })?;
        found.push(PathPackage {
            directory: (!directory.is_empty())
                .then(|| RepoPath::new(directory.to_owned()))
                .transpose()
                .map_err(|error| uncacheable(manifest, root, &error.to_string()))?,
            build_script: package
                .targets
                .iter()
                .any(|target| target.kind.iter().any(|kind| kind == "custom-build")),
            name: package.name,
        });
    }
    Ok(found)
}

fn scratch_directory() -> Result<PathBuf, CiError> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let path = std::env::temp_dir().join(format!("velnor-nested-{}-{stamp}", std::process::id()));
    let failed =
        |error: std::io::Error| CiError::new(format!("cannot create {}: {error}", path.display()));
    fs::create_dir(&path).map_err(failed)?;
    fs::canonicalize(&path).map_err(failed)
}
