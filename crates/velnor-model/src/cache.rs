// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ids::{JobId, RepoPath, RootSlug};

mod layout;
mod outputs;

pub use layout::{
    CACHE_COMPAT_LENGTH, CacheKeyLayout, CacheKeySegment, DIRECT_SOURCES_OWNER, LOCK_OUTPUT_PREFIX,
    PRIVATE_SOURCES_TAG, PRIVATE_TARGET_TAG, RUNNER_ARCH_MAX_LENGTH, RUNNER_OS_MAX_LENGTH,
    SHARED_SOURCES_OWNER, TOOLS_ANCHOR_LENGTH, json_char_bytes, json_string_bytes,
};
pub use outputs::{
    BASE_PREFIX_OUTPUT, BASE_SAVE_OUTPUT, CacheLaneOutput, PUBLIC_SOURCES_STEP,
    PUBLIC_VERDICTS_OUTPUT, SOURCES_PREFIX_OUTPUT, SOURCES_SAVED_OUTPUT, cache_lane_outputs,
};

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
            Self::Tools { .. } => "tools",
            Self::Sources { .. } => "sources",
            Self::Target { .. } => "target",
            Self::Delta { .. } => "delta",
        }
    }

    #[must_use]
    pub fn paths(&self) -> Vec<CachePath> {
        match self {
            Self::Tools { tree, .. } => {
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
