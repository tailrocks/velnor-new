// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::error::CiError;
use crate::release::PlainName;
use crate::release_notes::{release_draft, releases};
use crate::release_recover::{DraftListing, Expected};
use velnor_model::{RepoPath, RustMetadata};
use velnor_release::{DEFAULT_RELEASE_APP_SLUG, ExpectedRelease, expected_releases};

const RECOVERY_TOKEN_VARIABLE: &str = "VELNOR_RELEASE_RECOVERY_TOKEN";
const CHANGELOG: &str = "CHANGELOG.md";
const CHANGELOG_LIMIT: u64 = 1 << 20;

pub(super) fn recovery_token(app: &PlainName) -> Result<(String, DraftListing), CiError> {
    if app.as_str() == DEFAULT_RELEASE_APP_SLUG {
        return Ok((super::token()?, DraftListing::Partial));
    }
    std::env::var(RECOVERY_TOKEN_VARIABLE)
        .ok()
        .filter(|token| !token.is_empty())
        .map(|token| (token, DraftListing::Complete))
        .ok_or_else(|| {
            CiError::new(format!(
                "set {RECOVERY_TOKEN_VARIABLE} to a token of {app} with push access, because GitHub lists draft releases only for such a caller"
            ))
        })
}

pub(super) fn expected(configs: &[PathBuf]) -> Result<BTreeMap<String, Expected>, CiError> {
    let top = std::env::current_dir()
        .map_err(|e| CiError::new(format!("cannot read the working folder: {e}")))?;
    let mut files = Vec::new();
    for path in configs {
        let text = fs::read_to_string(path)
            .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))?;
        files.push((super::release::relative_to(&top, path), text));
    }
    let roots: Vec<String> = configs
        .iter()
        .map(|path| super::release::root_of(&top, path))
        .collect();
    let known = super::manifests::read(&top, &roots)?;
    let mut tags = BTreeMap::new();
    for release in
        expected_releases(&files, &known.metadata, &known.versions).map_err(CiError::new)?
    {
        let wanted = wanted(&top, &files, &known.metadata, &release);
        if let Some(other) = tags.insert(release.package.clone(), wanted) {
            return Err(CiError::new(format!(
                "package {} is released as {} and as {}",
                release.package, other.tag, release.tag
            )));
        }
    }
    Ok(tags)
}

fn wanted(
    top: &Path,
    files: &[(String, String)],
    metadata: &BTreeMap<RepoPath, RustMetadata>,
    release: &ExpectedRelease,
) -> Expected {
    let folders: Vec<&str> = metadata
        .values()
        .flat_map(|workspace| &workspace.members)
        .filter(|member| member.name.as_str() == release.package)
        .map(|member| {
            member
                .manifest
                .as_str()
                .rsplit_once('/')
                .map_or(".", |(dir, _)| dir)
        })
        .collect();
    let folder = match folders.as_slice() {
        [folder] => Ok(*folder),
        _ => Err(format!(
            "{} workspace members are named {}",
            folders.len(),
            release.package
        )),
    };
    let config = folder
        .as_ref()
        .ok()
        .and_then(|folder| config_covering(files, folder));
    let draft = match (&folder, config) {
        (Ok(folder), Some(config)) => {
            release_draft(config, &release.package, &release.version, || {
                read_changelog(top, folder)
            })
        }
        (Ok(folder), None) => Err(format!("no release-plz.toml covers {folder}").into()),
        (Err(reason), _) => Err(reason.clone().into()),
    };
    Expected {
        tag: release.tag.clone(),
        lead: config.is_none_or(|config| releases(config, &release.package)),
        draft,
    }
}

fn config_covering<'a>(files: &'a [(String, String)], folder: &str) -> Option<&'a str> {
    files
        .iter()
        .filter(|(file, _)| {
            let root = file.rsplit_once('/').map_or(".", |(root, _)| root);
            root == "." || folder == root || folder.starts_with(&format!("{root}/"))
        })
        .max_by_key(|(file, _)| file.len())
        .map(|(_, config)| config.as_str())
}

fn read_changelog(top: &Path, folder: &str) -> Result<String, String> {
    let unreadable = |e: std::io::Error| format!("cannot read {folder}/{CHANGELOG}: {e}");
    let file = top
        .join(folder)
        .join(CHANGELOG)
        .canonicalize()
        .map_err(unreadable)?;
    let inside = top.canonicalize().map_err(unreadable)?;
    if !file.starts_with(&inside) {
        return Err(format!("{folder}/{CHANGELOG} is outside the checkout"));
    }
    if !file.is_file() {
        return Err(format!("{folder}/{CHANGELOG} is not a file"));
    }
    let mut text = String::new();
    fs::File::open(&file)
        .map_err(unreadable)?
        .take(CHANGELOG_LIMIT + 1)
        .read_to_string(&mut text)
        .map_err(unreadable)?;
    if text.len() as u64 > CHANGELOG_LIMIT {
        return Err(format!(
            "{folder}/{CHANGELOG} is larger than {CHANGELOG_LIMIT} bytes"
        ));
    }
    Ok(text)
}
