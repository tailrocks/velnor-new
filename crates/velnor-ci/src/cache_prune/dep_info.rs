// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use crate::cargo_artifacts::CargoArtifact;

const TOOL_VARIABLES: [&str; 20] = [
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
    "CLIPPY_ARGS",
    "CLIPPY_CONF_DIR",
    "CARGO_MANIFEST_DIR",
    "CARGO_CRATE_NAME",
    "CARGO_BIN_NAME",
    "CARGO_PRIMARY_PACKAGE",
];

fn public_variable(line: &str) -> bool {
    let Some(variable) = line.strip_prefix("# env-dep:") else {
        return true;
    };
    let name = variable.split('=').next().unwrap_or(variable);
    TOOL_VARIABLES.contains(&name)
}

fn dep_info_is_public(rmeta: &str) -> bool {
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
    for path in entries.flatten().map(|entry| entry.path()) {
        let is_unit_dep_info = path.extension().is_some_and(|ext| ext == "d")
            && path.to_str().and_then(super::unit_hash) == Some(hash);
        if !is_unit_dep_info {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(&path) else {
            return false;
        };
        if !text.lines().all(public_variable) {
            return false;
        }
        seen = true;
    }
    seen
}

pub(super) fn reads_only_cargo_identity(artifact: &CargoArtifact) -> bool {
    artifact
        .filenames
        .iter()
        .filter(|name| {
            Path::new(name)
                .extension()
                .is_some_and(|ext| ext == "rmeta")
        })
        .all(|name| dep_info_is_public(name))
}
