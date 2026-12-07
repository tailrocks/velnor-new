// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use crate::error::ReleaseError;
use crate::git_ref;
use crate::groups::{check_groups, followed_groups, is_follower};
use crate::settings::{Document, Settings, executable_key, refuse_unlisted_key};
use crate::tag::{PACKAGE_WILDCARD, TagPattern, checked};
use crate::timeout;

const DEFAULT_PR_BRANCH_PREFIX: &str = "release-plz-";

#[derive(Debug, Clone)]
pub(crate) struct Package {
    pub(crate) name: String,
    pub(crate) tag_pattern: TagPattern,
    /// The `version_group` of a package that shares its lead's tag, set only
    /// for a group whose followers turn their own tag and release off.
    pub(crate) group: Option<String>,
}

#[derive(Debug, Clone)]
pub(crate) struct RootConfig {
    pub(crate) root: String,
    pub(crate) pr_branch_prefix: String,
    pub(crate) publishes_to_crates_io: bool,
    pub(crate) packages: Vec<Package>,
    pub(crate) workspace_tags: Vec<TagPattern>,
    entries: BTreeMap<String, bool>,
    unreleased: BTreeSet<String>,
    unlisted_publish: bool,
    pub(crate) listed_nanos: u128,
    pub(crate) unlisted_publish_nanos: u128,
    pub(crate) unlisted_check_nanos: u128,
}

impl RootConfig {
    /// The packages that own a tag: one per `version_group`, every other
    /// package on its own.
    pub(crate) fn tag_owners(&self) -> impl Iterator<Item = &Package> {
        let mut seen = BTreeSet::new();
        self.packages.iter().filter(move |package| {
            package
                .group
                .as_ref()
                .is_none_or(|group| seen.insert(group))
        })
    }

    pub(crate) fn releases(&self, package: &str) -> bool {
        !self.unreleased.contains(package)
    }

    pub(crate) fn excludes(&self, package: &str) -> bool {
        self.unreleased.contains(package)
    }

    /// Whether a `[[package]]` entry names `package`, released or not.
    pub(crate) fn lists(&self, package: &str) -> bool {
        self.entries.contains_key(package)
    }

    pub(crate) fn settle_publishing(&mut self, unlisted_member: bool) {
        self.publishes_to_crates_io = self.entries.values().any(|publishes| *publishes)
            || (self.unlisted_publish && unlisted_member);
    }

    pub(crate) fn publishes(&self, package: &str) -> bool {
        self.publishes_to_crates_io
            && self
                .entries
                .get(package)
                .copied()
                .unwrap_or(self.unlisted_publish)
    }
}

fn check_package(
    root: &str,
    package: Option<&str>,
    settings: &Settings,
    follower: bool,
) -> Result<(), ReleaseError> {
    if let Some(value) = &settings.publish_timeout
        && !timeout::is_duration(value)
    {
        return Err(ReleaseError::InvalidPublishTimeout {
            root: root.to_owned(),
            value: value.clone(),
        });
    }
    let owned = || (root.to_owned(), package.map(str::to_owned));
    if settings.release_always != Some(false) {
        return Err(ReleaseError::ReleaseAlwaysNotFalse {
            root: root.to_owned(),
        });
    }
    if settings.git_release_draft != Some(true) {
        let (root, package) = owned();
        return Err(ReleaseError::GitReleaseDraftNotTrue { root, package });
    }
    if settings.semver_check != Some(false) {
        let (root, package) = owned();
        return Err(ReleaseError::SemverCheckNotFalse { root, package });
    }
    for (field, value) in [
        ("git_tag_enable", settings.git_tag_enable),
        ("git_release_enable", settings.git_release_enable),
    ] {
        if value == Some(false) && !follower {
            let (root, package) = owned();
            return Err(ReleaseError::ReleaseSwitchOff {
                root,
                package,
                field,
            });
        }
    }
    if settings.publish == Some(true) && settings.git_only == Some(true) {
        let (root, package) = owned();
        return Err(ReleaseError::PublishWithGitOnly { root, package });
    }
    if settings.publishes_to_crates_io() && settings.publish_no_verify != Some(true) {
        let (root, package) = owned();
        return Err(ReleaseError::PublishWithoutNoVerify { root, package });
    }
    Ok(())
}

pub(crate) fn valid_crates_io_name(name: &str) -> bool {
    name.len() <= 64
        && name.starts_with(|c: char| c.is_ascii_alphabetic())
        && valid_package_name(name)
        && !windows_reserved(name)
}

fn windows_reserved(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    matches!(lower.as_str(), "con" | "prn" | "aux" | "nul")
        || ["com", "lpt"].iter().any(|prefix| {
            lower
                .strip_prefix(prefix)
                .is_some_and(|digit| matches!(digit.as_bytes(), [b'1'..=b'9']))
        })
}

pub(crate) fn valid_package_name(name: &str) -> bool {
    let mut bytes = name.bytes();
    bytes
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic() || first == b'_')
        && bytes.all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-'))
}

fn publishes(workspace: &Settings, released: &[Released]) -> bool {
    (workspace.release != Some(false) && workspace.publishes_to_crates_io())
        || released
            .iter()
            .any(|(_, settings, _)| settings.publishes_to_crates_io())
}

fn parse_document(root: &str, text: &str) -> Result<Document, ReleaseError> {
    let invalid = |error: toml::de::Error| ReleaseError::InvalidToml {
        file: format!("{root}/release-plz.toml"),
        message: error.to_string(),
    };
    let document: Document = toml::from_str(text).map_err(invalid)?;
    let raw: toml::Value = toml::from_str(text).map_err(invalid)?;
    match executable_key(&raw) {
        Some(key) => Err(ReleaseError::ExecutableConfig {
            root: root.to_owned(),
            key,
        }),
        None => refuse_package_publish_timeout(root, &document)
            .and_then(|()| refuse_unlisted_key(root, &raw))
            .map(|()| document),
    }
}

/// A released package: its name, its settings over the workspace's, and its
/// `version_group`.
pub(crate) type Released = (String, Settings, Option<String>);

fn released_packages(root: &str, document: &Document) -> Result<Vec<Released>, ReleaseError> {
    let mut released = Vec::new();
    for (index, entry) in document.package.iter().enumerate() {
        if document.package[..index]
            .iter()
            .any(|earlier| earlier.name == entry.name)
        {
            return Err(ReleaseError::DuplicatePackage {
                root: root.to_owned(),
                package: entry.name.clone(),
            });
        }
        if !valid_package_name(&entry.name) {
            return Err(ReleaseError::InvalidPackageName {
                root: root.to_owned(),
                package: entry.name.clone(),
            });
        }
        let effective = entry.settings.over(&document.workspace);
        if effective.release != Some(false) {
            released.push((entry.name.clone(), effective, entry.version_group.clone()));
        } else if let Some(template) = effective.git_tag_name.as_deref() {
            checked(template, &entry.name, root, Some(&entry.name))?;
        }
    }
    Ok(released)
}

fn workspace_tags(
    root: &str,
    workspace: &Settings,
    nothing_listed: bool,
) -> Result<Vec<TagPattern>, ReleaseError> {
    if workspace.release == Some(false) {
        return if nothing_listed {
            Err(ReleaseError::RootReleasesNothing {
                root: root.to_owned(),
            })
        } else {
            Ok(Vec::new())
        };
    }
    let Some(template) = workspace.git_tag_name.as_deref() else {
        return Err(ReleaseError::MissingGitTagName {
            root: root.to_owned(),
            package: None,
        });
    };
    let pattern = checked(template, PACKAGE_WILDCARD, root, None)?;
    check_package(root, None, workspace, false)?;
    Ok(vec![pattern])
}

fn refuse_package_publish_timeout(root: &str, document: &Document) -> Result<(), ReleaseError> {
    match document
        .package
        .iter()
        .find(|entry| entry.settings.publish_timeout.is_some())
    {
        Some(entry) => Err(ReleaseError::PackagePublishTimeout {
            root: root.to_owned(),
            package: entry.name.clone(),
        }),
        None => Ok(()),
    }
}

pub(crate) fn read(root: &str, text: &str) -> Result<RootConfig, ReleaseError> {
    let document = parse_document(root, text)?;
    let workspace = &document.workspace;
    if workspace.release_always != Some(false) {
        return Err(ReleaseError::ReleaseAlwaysNotFalse {
            root: root.to_owned(),
        });
    }
    let prefix = workspace
        .pr_branch_prefix
        .clone()
        .unwrap_or_else(|| DEFAULT_PR_BRANCH_PREFIX.to_owned());
    if prefix.trim().is_empty() {
        return Err(ReleaseError::EmptyPrBranchPrefix {
            root: root.to_owned(),
        });
    }
    if !git_ref::is_valid(&format!("refs/heads/{prefix}x")) {
        return Err(ReleaseError::InvalidPrBranchPrefix {
            root: root.to_owned(),
            prefix,
        });
    }
    let released = released_packages(root, &document)?;
    let mut packages = Vec::new();
    let followed = followed_groups(&released);
    for (name, settings, group) in &released {
        let Some(template) = settings.git_tag_name.as_deref() else {
            return Err(ReleaseError::MissingGitTagName {
                root: root.to_owned(),
                package: Some(name.clone()),
            });
        };
        let tag_pattern = checked(template, name, root, Some(name))?;
        let group = group.clone().filter(|group| followed.contains(group));
        check_package(
            root,
            Some(name),
            settings,
            group.is_some() && is_follower(settings),
        )?;
        packages.push(Package {
            name: name.clone(),
            tag_pattern,
            group,
        });
    }
    check_groups(root, &released, &packages)?;
    let workspace_tags = workspace_tags(root, workspace, document.package.is_empty())?;
    let publishes_to_crates_io = publishes(workspace, &released);
    let entries = document
        .package
        .iter()
        .map(|entry| {
            let effective = entry.settings.over(workspace);
            (
                entry.name.clone(),
                effective.release != Some(false) && effective.publishes_to_crates_io(),
            )
        })
        .collect();
    let unreleased = document
        .package
        .iter()
        .filter(|entry| entry.settings.over(workspace).release == Some(false))
        .map(|entry| entry.name.clone())
        .collect();
    let listed_nanos = released
        .iter()
        .map(|(_, settings, _)| settings.registry_check_and_publish_nanos())
        .fold(0u128, u128::saturating_add);
    Ok(RootConfig {
        listed_nanos,
        unlisted_publish_nanos: workspace.publish_nanos(),
        unlisted_check_nanos: if workspace.release != Some(false)
            && workspace.publishes_to_crates_io()
        {
            workspace.publish_nanos()
        } else {
            0
        },
        entries,
        unreleased,
        unlisted_publish: workspace.release != Some(false) && workspace.publishes_to_crates_io(),
        root: root.to_owned(),
        publishes_to_crates_io,
        pr_branch_prefix: prefix,
        packages,
        workspace_tags,
    })
}

pub fn release_tag_patterns(root: &str, text: &str) -> Result<BTreeSet<String>, ReleaseError> {
    let config = read(root, text)?;
    Ok(config
        .packages
        .iter()
        .map(|package| &package.tag_pattern)
        .chain(&config.workspace_tags)
        .map(|pattern| pattern.as_str().to_owned())
        .collect())
}

/// Each package that shares a tag with the other members of its
/// `version_group`, mapped to the group's name.
pub fn release_version_groups(
    root: &str,
    text: &str,
) -> Result<BTreeMap<String, String>, ReleaseError> {
    Ok(read(root, text)?
        .packages
        .into_iter()
        .filter_map(|package| Some((package.name, package.group?)))
        .collect())
}

pub fn release_pr_branch_prefix(root: &str, text: &str) -> Result<String, ReleaseError> {
    Ok(read(root, text)?.pr_branch_prefix)
}

pub(crate) fn root_of(file: &str) -> &str {
    match file.rsplit_once('/') {
        Some((root, _)) if !root.is_empty() => root,
        _ => ".",
    }
}
