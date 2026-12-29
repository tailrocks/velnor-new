// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use crate::cargo_artifacts::CargoArtifact;

const TOOL_VARIABLES: [&str; 18] = [
    "CARGO_PKG_AUTHORS",
    "CARGO_PKG_DESCRIPTION",
    "CARGO_PKG_HOMEPAGE",
    "CARGO_PKG_LICENSE",
    "CARGO_PKG_LICENSE_FILE",
    "CARGO_PKG_NAME",
    "CARGO_PKG_README",
    "CARGO_PKG_REPOSITORY",
    "CARGO_PKG_RUST_VERSION",
    "CARGO_PKG_VERSION",
    "CARGO_PKG_VERSION_MAJOR",
    "CARGO_PKG_VERSION_MINOR",
    "CARGO_PKG_VERSION_PATCH",
    "CARGO_PKG_VERSION_PRE",
    "CARGO_MANIFEST_DIR",
    "CARGO_CRATE_NAME",
    "CARGO_BIN_NAME",
    "CARGO_PRIMARY_PACKAGE",
];

fn public_variable(line: &str, clippy: bool) -> bool {
    let Some(variable) = line.strip_prefix("# env-dep:") else {
        return true;
    };
    let (name, value) = variable.split_once('=').unwrap_or((variable, ""));
    value.is_empty() || TOOL_VARIABLES.contains(&name) || (clippy && name == "CLIPPY_ARGS")
}

fn fingerprint_directory(rmeta: &str, package: &str) -> Option<PathBuf> {
    let output = Path::new(rmeta).parent()?;
    let parent = output.parent()?;
    match output.file_name()?.to_str()? {
        "out" if super::is_hash(parent.file_name()?.to_str()?) => Some(parent.join("fingerprint")),
        "deps" => Some(
            parent
                .join(".fingerprint")
                .join(format!("{package}-{}", super::artifact_hash(rmeta)?)),
        ),
        _ => None,
    }
}

fn no_cached_diagnostics(rmeta: &str, package: &str) -> bool {
    let Some(fingerprint) = fingerprint_directory(rmeta, package) else {
        return false;
    };
    let Ok(mut entries) = std::fs::read_dir(fingerprint) else {
        return false;
    };
    entries.all(|entry| {
        entry.is_ok_and(|entry| {
            !entry.file_name().to_string_lossy().starts_with("output-")
                || std::fs::read_to_string(entry.path()).is_ok_and(|text| {
                    text.lines().all(|line| {
                        line.is_empty() || line.contains(r#""$message_type":"unused_extern""#)
                    })
                })
        })
    })
}

fn dep_info_is_public(rmeta: &str, clippy: bool) -> bool {
    let Some(hash) = super::artifact_hash(rmeta) else {
        return false;
    };
    let Some(parent) = Path::new(rmeta).parent() else {
        return false;
    };
    let Ok(entries) = std::fs::read_dir(parent) else {
        return false;
    };
    let mut seen = false;
    for entry in entries {
        let Ok(entry) = entry else {
            return false;
        };
        let path = entry.path();
        let is_unit_dep_info = path.extension().is_some_and(|ext| ext == "d")
            && path.to_str().and_then(super::unit_hash) == Some(hash);
        if !is_unit_dep_info {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            return false;
        };
        if !text.lines().all(|line| public_variable(line, clippy)) {
            return false;
        }
        seen = true;
    }
    seen
}

pub(super) fn is_public(artifact: &CargoArtifact, package: &str, clippy: bool) -> bool {
    artifact
        .filenames
        .iter()
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|ext| ext == "rmeta")
        })
        .all(|name| dep_info_is_public(name, clippy) && no_cached_diagnostics(name, package))
}
