// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use crate::exec::ExecError;

async fn resolve(path: &Path) -> Result<PathBuf, ExecError> {
    tokio::fs::canonicalize(path)
        .await
        .map_err(|source| ExecError::io(format!("resolve PATH entry {}", path.display()), source))
}

fn unexportable(entry: &str) -> Option<&'static str> {
    if entry.contains(['\n', '\r']) {
        Some("a newline")
    } else if entry.contains(':') {
        Some("a path separator")
    } else {
        None
    }
}

pub(super) async fn require_confined(
    entries: &[String],
    directories: &[(&str, &Path)],
) -> Result<(), ExecError> {
    let mut real = Vec::with_capacity(directories.len());
    for (_, directory) in directories {
        real.push(resolve(directory).await?);
    }
    for entry in entries {
        if let Some(found) = unexportable(entry) {
            return Err(ExecError::Invalid(format!(
                "mise policy: PATH entry {} contains {found}",
                entry.escape_debug()
            )));
        }
        let path = Path::new(entry);
        let in_store = directories
            .iter()
            .any(|(_, directory)| path.starts_with(directory));
        if !in_store {
            return Err(ExecError::Invalid(format!(
                "mise policy: PATH entry {entry} is outside the read-only tools store"
            )));
        }
        let resolved = resolve(path).await?;
        if !real.iter().any(|directory| resolved.starts_with(directory)) {
            return Err(ExecError::Invalid(format!(
                "mise policy: PATH entry {entry} resolves to {} outside the read-only tools store",
                resolved.display()
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
