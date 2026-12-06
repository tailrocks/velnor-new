// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::{BaseScope, CacheKey, CacheRoot, JobId, LockIdentity, RepoPath, RootSlug, ToolsAnchor};

pub const CACHE_COMPAT_LENGTH: usize = 16;
pub const TOOLS_ANCHOR_LENGTH: usize = 64;
pub const LOCK_OUTPUT_PREFIX: &str = "lock_";
pub const RUNNER_OS_MAX_LENGTH: usize = "Windows".len();
pub const RUNNER_ARCH_MAX_LENGTH: usize = "ARM64".len();
pub const SHARED_SOURCES_OWNER: &str = "all.roots";
pub const PRIVATE_SOURCES_TAG: &str = "private-src";
pub const PRIVATE_TARGET_TAG: &str = "private-tgt";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheKeySegment {
    Text(String),
    Host,
    TargetOwner { job: JobId, root: RootSlug },
    Compat,
    Locks(Vec<RepoPath>),
    RootLock(RootSlug),
    SourcesLocks,
    Mise,
    Commit,
    RunId,
    PullRequest,
    DeltaBase(RootSlug),
    ToolsAnchor(ToolsAnchor),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CacheKeyLayout {
    pub segments: Vec<CacheKeySegment>,
    pub fallback_lengths: &'static [usize],
}

impl CacheKeySegment {
    #[must_use]
    pub fn json_content_max_bytes(&self) -> usize {
        match self {
            Self::Text(text) => json_string_bytes(text).saturating_sub(2),
            Self::Host => RUNNER_OS_MAX_LENGTH + 1 + RUNNER_ARCH_MAX_LENGTH,
            Self::TargetOwner { job, root } => json_string_bytes(job.as_str())
                .saturating_sub(2)
                .saturating_add(1)
                .saturating_add(json_string_bytes(root.as_str()).saturating_sub(2))
                .saturating_add(1 + (RUNNER_OS_MAX_LENGTH + 1 + RUNNER_ARCH_MAX_LENGTH)),
            Self::Compat => CACHE_COMPAT_LENGTH,
            Self::ToolsAnchor(_) => TOOLS_ANCHOR_LENGTH,
            _ => usize::MAX,
        }
    }
}

impl CacheKey {
    #[must_use]
    pub const fn tag(&self) -> &'static str {
        match self {
            Self::Tools { .. } => "tools",
            Self::Sources {
                scope: BaseScope::Shared,
                ..
            } => "src",
            Self::Sources {
                scope: BaseScope::PrivateRepo,
                ..
            } => PRIVATE_SOURCES_TAG,
            Self::Target {
                scope: BaseScope::Shared,
                ..
            } => "tgt",
            Self::Target {
                scope: BaseScope::PrivateRepo,
                ..
            } => PRIVATE_TARGET_TAG,
            Self::Delta { .. } => "dlt",
        }
    }

    #[must_use]
    pub fn layout(&self) -> CacheKeyLayout {
        use CacheKeySegment::{
            Commit, Compat, DeltaBase, Host, Locks, Mise, PullRequest, RunId, SourcesLocks,
            TargetOwner, Text,
        };
        let (segments, fallback_lengths): (Vec<_>, &'static [usize]) = match self {
            Self::Tools { anchor, .. } => {
                let mut segments = vec![
                    Text("velnor".into()),
                    Text(self.tag().into()),
                    Host,
                    Mise,
                    Locks(vec![RepoPath::from_static("mise.lock")]),
                ];
                if *anchor != ToolsAnchor::Unanchored {
                    segments.push(CacheKeySegment::ToolsAnchor(anchor.clone()));
                }
                (segments, &[])
            }
            Self::Sources { registry, .. } => {
                let mut segments = vec![
                    Text("velnor".into()),
                    Text(self.tag().into()),
                    Host,
                    Text(SHARED_SOURCES_OWNER.into()),
                ];
                let fallback: &'static [usize] = if let Some(registry) = registry.segment() {
                    segments.push(Text(registry.into()));
                    &[5]
                } else {
                    &[4]
                };
                segments.push(SourcesLocks);
                (segments, fallback)
            }
            Self::Target { job, root, .. } => (
                vec![
                    Text("velnor".into()),
                    Text(self.tag().into()),
                    TargetOwner {
                        job: job.clone(),
                        root: root.slug().clone(),
                    },
                    Compat,
                    lock_segment(root),
                    Commit,
                    RunId,
                ],
                &[5, 4],
            ),
            Self::Delta { job, root, .. } => (
                vec![
                    Text("velnor".into()),
                    Text(self.tag().into()),
                    PullRequest,
                    TargetOwner {
                        job: job.clone(),
                        root: root.slug().clone(),
                    },
                    Compat,
                    DeltaBase(root.slug().clone()),
                    RunId,
                ],
                &[6],
            ),
        };
        CacheKeyLayout {
            segments,
            fallback_lengths,
        }
    }
}

fn lock_segment(root: &CacheRoot) -> CacheKeySegment {
    match root.lock_identity() {
        LockIdentity::File => CacheKeySegment::Locks(root.locks().to_vec()),
        LockIdentity::Members => CacheKeySegment::RootLock(root.slug().clone()),
    }
}

#[must_use]
pub fn json_string_bytes(text: &str) -> usize {
    text.chars()
        .fold(2_usize, |bytes, c| bytes.saturating_add(json_char_bytes(c)))
}

#[must_use]
pub const fn json_char_bytes(c: char) -> usize {
    match c {
        '"' | '\\' => 2,
        c if c.is_control() => 6,
        c if c.is_ascii() => 1,
        c => 6 * c.len_utf16(),
    }
}
