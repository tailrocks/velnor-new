// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_model::{PathGlob, RepoPath, RustCiConfig};

use crate::config::excluded;
use crate::config_glob::unsupported_glob;
use crate::detect::tracked_manifests;
use crate::error::Reason;
use crate::select::relative;

pub(crate) fn excludes(entries: Vec<String>) -> Result<Vec<PathGlob>, Reason> {
    let invalid = |value| Reason::InvalidValue {
        key: "exclude",
        value,
    };
    entries
        .into_iter()
        .map(|entry| {
            unsupported_glob("exclude", &entry)?;
            PathGlob::new(entry.trim_end_matches('/')).map_err(|_| invalid(entry))
        })
        .collect()
}

pub(crate) struct InferredSources<'a> {
    config: &'a RustCiConfig,
    excluded_dirs: Vec<RepoPath>,
}

impl<'a> InferredSources<'a> {
    pub(crate) fn new(config: &'a RustCiConfig, tracked: &BTreeSet<RepoPath>) -> Self {
        let excluded_dirs = if config.exclude.is_empty() {
            Vec::new()
        } else {
            tracked_manifests(tracked)
                .filter(|manifest| excluded(config, manifest))
                .filter_map(RepoPath::parent)
                .collect()
        };
        Self {
            config,
            excluded_dirs,
        }
    }

    pub(crate) fn contains(
        &self,
        base: Option<&RepoPath>,
        member_manifest: Option<&RepoPath>,
        path: &RepoPath,
    ) -> bool {
        relative(base, path).is_some()
            && !self.config.exclude.iter().any(|glob| {
                glob.matches(path)
                    && !member_manifest.is_some_and(|manifest| glob.matches(manifest))
            })
            && !self.excluded_dirs.iter().any(|directory| {
                relative(base, directory).is_some() && relative(Some(directory), path).is_some()
            })
    }
}
