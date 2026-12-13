// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::Deserialize;
use velnor_model::{InputKey, InputOwner, RepoPath};
use velnor_rust::{Located, dep_info_paths, locate};

use super::bounded::read;
use super::dep_info::resolved;
use super::{Audit, test_runs};
use crate::error::CiError;
use crate::io::SOURCE_LIMIT;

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
    dependencies: Vec<Dependency>,
}

#[derive(Deserialize)]
struct Dependency {
    name: String,
    kind: Option<String>,
    path: Option<PathBuf>,
}

#[derive(Deserialize)]
struct Target {
    kind: Vec<String>,
}

struct PathPackage {
    name: String,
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
        let readers = self.found.entry(InputKey::Everything).or_default();
        for member in self.owners.workspace_members(&manifest) {
            readers.insert(InputOwner::at(
                member.name().clone(),
                member.manifest().clone(),
            ));
        }
        Ok(())
    }

    pub(super) fn refuse_nested_reads(
        &mut self,
        index: usize,
        declared: &Path,
        file: &Path,
    ) -> Result<(), CiError> {
        let total = &mut self.target_bytes[index];
        let paths = dep_info_paths(&read(file, total, SOURCE_LIMIT, "dep-info file")?);
        let workspace = self.roots[index].clone();
        let rooted = paths.first().is_some_and(|path| {
            !matches!(locate(self.repository, &workspace, path), Located::Outside)
        });
        if !rooted
            && !paths
                .iter()
                .any(|path| self.repository_file(&workspace, path))
        {
            return Ok(());
        }
        let own = resolved(declared)?;
        self.refuse_unexplained_reads(&workspace, index, Some(&own), file, &paths)
    }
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
    let source = scratch.0.join("src");
    let prefix = format!("--prefix={}/", source.display());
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
    let copied_manifest = source.join(manifest.as_str());
    let manifest_directory = copied_manifest.parent().unwrap_or(&source);
    let mut command = Command::new("cargo");
    command
        .current_dir(manifest_directory)
        .args([
            "metadata",
            "--format-version=1",
            "--locked",
            "--all-features",
        ])
        .arg("--manifest-path")
        .arg(&copied_manifest);
    crate::cargo_run::leave_cargo_run(&mut command);
    let output = command
        .output()
        .map_err(|error| uncacheable(manifest, root, &format!("cargo did not start: {error}")))?;
    if !output.status.success() {
        return Err(uncacheable(
            manifest,
            root,
            &format!(
                "cargo metadata --locked failed: {}",
                String::from_utf8_lossy(&output.stderr).trim()
            ),
        ));
    }
    let metadata: Metadata = serde_json::from_slice(&output.stdout)
        .map_err(|error| uncacheable(manifest, root, &error.to_string()))?;
    let local: Vec<Package> = metadata
        .packages
        .into_iter()
        .filter(|package| package.source.is_none())
        .collect();
    if let Some(dependency) = unresolved_path_dependency(&local) {
        return Err(uncacheable(
            manifest,
            root,
            &format!(
                "the path dependency {dependency} is not resolved with all features, so its build script cannot be ruled out"
            ),
        ));
    }
    let mut found = Vec::new();
    for package in local {
        let directory = package
            .manifest_path
            .parent()
            .and_then(|directory| directory.strip_prefix(&source).ok())
            .and_then(|relative| relative.to_str());
        if !directory.is_some_and(|relative| {
            relative.is_empty() || RepoPath::new(relative.to_owned()).is_ok()
        }) {
            return Err(uncacheable(
                manifest,
                root,
                &format!(
                    "the path package {} lies outside the repository",
                    package.name
                ),
            ));
        }
        found.push(PathPackage {
            build_script: package
                .targets
                .iter()
                .any(|target| target.kind.iter().any(|kind| kind == "custom-build")),
            name: package.name,
        });
    }
    Ok(found)
}

fn unresolved_path_dependency(local: &[Package]) -> Option<&str> {
    let resolved: BTreeSet<&Path> = local
        .iter()
        .filter_map(|package| package.manifest_path.parent())
        .collect();
    local
        .iter()
        .flat_map(|package| &package.dependencies)
        .filter(|dependency| dependency.kind.as_deref() != Some("dev"))
        .find(|dependency| {
            dependency
                .path
                .as_deref()
                .is_some_and(|path| !resolved.contains(path))
        })
        .map(|dependency| dependency.name.as_str())
}

fn scratch_directory() -> Result<PathBuf, CiError> {
    let temp = test_runs::runner_temp().ok_or_else(|| {
        CiError::new(
            "RUNNER_TEMP is not set, so there is no private place to copy the git index to",
        )
    })?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_nanos());
    let path = temp.join(format!("velnor-nested-{}-{stamp}", std::process::id()));
    let failed =
        |error: std::io::Error| CiError::new(format!("cannot create {}: {error}", path.display()));
    fs::DirBuilder::new()
        .mode(0o700)
        .create(&path)
        .map_err(failed)?;
    fs::canonicalize(&path).map_err(failed)
}
