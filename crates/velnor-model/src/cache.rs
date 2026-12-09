// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::cache_layout::{DIRECT_SOURCES_OWNER, SHARED_SOURCES_OWNER};
use crate::ids::{JobId, RepoPath, RootSlug};

const CARGO_LOCK: RepoPath = RepoPath::from_static("Cargo.lock");

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Host;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CacheRoot {
    slug: RootSlug,
    label: String,
    locks: Vec<RepoPath>,
    target_dir: RepoPath,
    lock: LockIdentity,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LockIdentity {
    #[default]
    File,
    Members,
}

impl CacheRoot {
    #[must_use]
    pub fn new(manifest: &RepoPath, target_dir: RepoPath) -> Self {
        Self {
            slug: RootSlug::of(manifest),
            label: manifest
                .parent()
                .map_or_else(|| ".".to_owned(), |directory| directory.to_string()),
            locks: vec![manifest.sibling(&CARGO_LOCK)],
            target_dir,
            lock: LockIdentity::File,
        }
    }

    #[must_use]
    pub fn group(
        slug: RootSlug,
        label: String,
        locks: Vec<RepoPath>,
        target_dir: RepoPath,
    ) -> Self {
        Self {
            slug,
            label,
            locks,
            target_dir,
            lock: LockIdentity::File,
        }
    }

    #[must_use]
    pub fn with_lock_identity(mut self, lock: LockIdentity) -> Self {
        self.lock = lock;
        self
    }

    #[must_use]
    pub fn lock_identity(&self) -> LockIdentity {
        self.lock
    }

    #[must_use]
    pub fn slug(&self) -> &RootSlug {
        &self.slug
    }

    #[must_use]
    pub fn label(&self) -> &str {
        &self.label
    }

    #[must_use]
    pub fn locks(&self) -> &[RepoPath] {
        &self.locks
    }

    #[must_use]
    pub fn target_dir(&self) -> &RepoPath {
        &self.target_dir
    }

    #[must_use]
    pub fn delta_dir(&self) -> String {
        format!("{}.velnor-delta", self.target_dir)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum AnchorSource {
    ThisJob,
    Job(JobId),
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToolsAnchor {
    Unanchored,
    Restored(AnchorSource),
    Recorded,
}

pub const TOOLS_STAGE_DIR: &str = "velnor-tools/cargo-bin";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ToolsTree {
    Standard,
    WithCargoProxies,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ToolsScope(Vec<String>);

impl ToolsScope {
    #[must_use]
    pub fn new(targets: impl IntoIterator<Item = impl Into<String>>) -> Self {
        Self(
            targets
                .into_iter()
                .map(Into::into)
                .collect::<std::collections::BTreeSet<_>>()
                .into_iter()
                .collect(),
        )
    }

    #[must_use]
    pub fn targets(&self) -> &[String] {
        &self.0
    }

    #[must_use]
    pub fn identity(&self) -> String {
        let mut bytes = Vec::new();
        for target in &self.0 {
            bytes.extend_from_slice(&(target.len() as u64).to_be_bytes());
            bytes.extend_from_slice(target.as_bytes());
        }
        crate::sha256_hex(&bytes)[..16].to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::ToolsScope;

    #[test]
    fn identity_distinguishes_embedded_delimiters_and_keeps_digest_grammar() {
        let embedded = ToolsScope::new(["a\0b"]);
        let split = ToolsScope::new(["a", "b"]);

        assert_ne!(embedded.identity(), split.identity());
        for identity in [embedded.identity(), split.identity()] {
            assert_eq!(identity.len(), 16);
            assert!(
                identity
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            );
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BaseScope {
    #[default]
    Shared,
    PrivateRepo,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SourcesRegistry {
    #[default]
    Primary,
    Direct,
}

impl SourcesRegistry {
    #[must_use]
    pub const fn owner(self) -> &'static str {
        match self {
            Self::Primary => SHARED_SOURCES_OWNER,
            Self::Direct => DIRECT_SOURCES_OWNER,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CacheKey {
    Tools {
        host: Host,
        anchor: ToolsAnchor,
        tree: ToolsTree,
    },
    ScopedTools {
        host: Host,
        anchor: ToolsAnchor,
        tree: ToolsTree,
        scope: ToolsScope,
    },
    Sources {
        host: Host,
        lane: CacheRoot,
        scope: BaseScope,
        registry: SourcesRegistry,
    },
    Target {
        job: JobId,
        root: CacheRoot,
        host: Host,
        scope: BaseScope,
    },
    Delta {
        job: JobId,
        root: CacheRoot,
        host: Host,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CachePath {
    MiseData,
    RustupHome,
    CargoBinStage,
    CargoRegistryIndex,
    CargoRegistryCache,
    CargoGitDb,
    Target(RepoPath),
    Delta(CacheRoot),
}

impl CacheKey {
    #[must_use]
    pub const fn family(&self) -> &'static str {
        match self {
            Self::Tools { .. } | Self::ScopedTools { .. } => "tools",
            Self::Sources { .. } => "sources",
            Self::Target { .. } => "target",
            Self::Delta { .. } => "delta",
        }
    }

    #[must_use]
    pub fn paths(&self) -> Vec<CachePath> {
        match self {
            Self::Tools { tree, .. } | Self::ScopedTools { tree, .. } => {
                let mut paths = vec![CachePath::MiseData, CachePath::RustupHome];
                if *tree == ToolsTree::WithCargoProxies {
                    paths.push(CachePath::CargoBinStage);
                }
                paths
            }
            Self::Sources { .. } => vec![
                CachePath::CargoRegistryIndex,
                CachePath::CargoRegistryCache,
                CachePath::CargoGitDb,
            ],
            Self::Target { root, .. } => {
                vec![CachePath::Target(root.target_dir().clone())]
            }
            Self::Delta { root, .. } => vec![CachePath::Delta(root.clone())],
        }
    }
}
