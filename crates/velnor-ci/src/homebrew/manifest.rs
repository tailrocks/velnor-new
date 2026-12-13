// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::SourceRepo;
use velnor_release::homebrew::{CrateMetadata, inspect_manifest};

use super::{TapSource, UpdateError};

const MANIFEST: &str = "Cargo.toml";

fn directory(manifest: &str) -> Vec<&str> {
    manifest
        .rsplit_once('/')
        .map_or_else(Vec::new, |(directory, _)| directory.split('/').collect())
}

fn manifest_in(components: &[&str]) -> String {
    components
        .iter()
        .copied()
        .chain(std::iter::once(MANIFEST))
        .collect::<Vec<_>>()
        .join("/")
}

fn explicit_workspace(manifest: &str, relative: &str) -> Option<String> {
    if relative.starts_with('/') || relative.contains('\\') {
        return None;
    }
    let mut stack = directory(manifest);
    for part in relative.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                stack.pop()?;
            }
            other => stack.push(other),
        }
    }
    Some(manifest_in(&stack))
}

fn enclosing_manifests(manifest: &str) -> Vec<String> {
    let parts = directory(manifest);
    (0..parts.len())
        .rev()
        .map(|depth| manifest_in(&parts[..depth]))
        .collect()
}

pub(super) fn crate_metadata(
    source: &dyn TapSource,
    repo: &SourceRepo,
    manifest: &str,
    commit: &str,
) -> Result<CrateMetadata, UpdateError> {
    let text =
        source
            .file_at(repo, manifest, commit)?
            .ok_or_else(|| UpdateError::ManifestMissing {
                manifest: manifest.to_owned(),
            })?;
    let shape = inspect_manifest(manifest, &text)?;
    if !shape.inherits {
        return Ok(CrateMetadata::from_manifests(manifest, &text, None)?);
    }
    let (path, workspace) = match &shape.workspace {
        Some(relative) => {
            let path = explicit_workspace(manifest, relative).ok_or_else(|| {
                UpdateError::WorkspaceOutsideRepository {
                    manifest: manifest.to_owned(),
                    workspace: relative.clone(),
                }
            })?;
            let found = source.file_at(repo, &path, commit)?.ok_or_else(|| {
                UpdateError::WorkspaceMissing {
                    manifest: manifest.to_owned(),
                }
            })?;
            (path, found)
        }
        None if shape.has_workspace_table => (manifest.to_owned(), text.clone()),
        None => nearest_workspace(source, repo, manifest, commit)?,
    };
    Ok(CrateMetadata::from_manifests(
        manifest,
        &text,
        Some((&path, &workspace)),
    )?)
}

fn nearest_workspace(
    source: &dyn TapSource,
    repo: &SourceRepo,
    manifest: &str,
    commit: &str,
) -> Result<(String, String), UpdateError> {
    for candidate in enclosing_manifests(manifest) {
        let Some(text) = source.file_at(repo, &candidate, commit)? else {
            continue;
        };
        if inspect_manifest(&candidate, &text)?.has_workspace_table {
            return Ok((candidate, text));
        }
    }
    Err(UpdateError::WorkspaceMissing {
        manifest: manifest.to_owned(),
    })
}
