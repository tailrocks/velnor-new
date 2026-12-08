// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::Command;

use crate::error::CiError;

fn trusted(root: &Path) -> bool {
    root.is_absolute() && root.parent().is_some()
}

pub(super) fn read_only_source_roots(workspace: &Path) -> Result<Vec<PathBuf>, CiError> {
    let mut roots = package_directories(workspace)?;
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    if let Ok(output) = Command::new(compiler).args(["--print", "sysroot"]).output()
        && output.status.success()
    {
        roots.push(PathBuf::from(
            String::from_utf8_lossy(&output.stdout).trim(),
        ));
    }
    roots.retain(|root| trusted(root));
    let resolved: Vec<PathBuf> = roots
        .iter()
        .filter_map(|root| std::fs::canonicalize(root).ok())
        .filter(|root| trusted(root))
        .collect();
    roots.extend(resolved);
    Ok(roots)
}

fn package_directories(workspace: &Path) -> Result<Vec<PathBuf>, CiError> {
    let mut directories = listed_directories(workspace, &[]).map_err(|error| {
        CiError::new(format!(
            "cannot list the dependency source directories: {error}"
        ))
    })?;
    if let Ok(more) = listed_directories(workspace, &["--all-features"]) {
        directories.extend(more);
    }
    Ok(directories)
}

fn listed_directories(workspace: &Path, features: &[&str]) -> Result<Vec<PathBuf>, String> {
    let cargo = crate::cargo_run::inherited_cargo().unwrap_or_else(|| "cargo".into());
    let output = Command::new(cargo)
        .args(["metadata", "--locked"])
        .args(features)
        .args(["--format-version", "1"])
        .current_dir(workspace)
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(String::from_utf8_lossy(&output.stderr).trim().to_owned());
    }
    let metadata: serde_json::Value =
        serde_json::from_slice(&output.stdout).map_err(|e| e.to_string())?;
    let packages = metadata
        .get("packages")
        .and_then(serde_json::Value::as_array)
        .ok_or("the metadata lists no packages")?;
    Ok(packages
        .iter()
        .filter(|package| {
            package
                .get("source")
                .is_some_and(|source| !source.is_null())
        })
        .filter_map(|package| package.get("manifest_path")?.as_str())
        .filter_map(|manifest| Path::new(manifest).parent().map(Path::to_path_buf))
        .collect())
}
