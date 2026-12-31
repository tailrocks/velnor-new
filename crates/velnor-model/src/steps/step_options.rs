// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ids::RootSlug;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupFilter {
    pub name: String,
    pub filter: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolsLocalVerb {
    Clear,
    Restore,
    Save,
    SaveChecked,
    Prime,
    RecordRestore,
    RecordSave,
    RecordSavedKey,
    AnchorReset,
    AnchorRestore,
    AnchorFind,
    AnchorFindAttempt,
    AnchorRead,
    Verify,
    VerifyNamed,
    VerifyNamedAnchor,
    Record,
    AnchorSave,
    AnchorSaveAttempt,
}

impl ToolsLocalVerb {
    #[must_use]
    pub fn checks_tools(self) -> bool {
        matches!(
            self,
            Self::Verify | Self::VerifyNamed | Self::VerifyNamedAnchor
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VerifiedSave {
    OnDefaultBranch,
    UnlessLocal,
    AnchoredOnDefaultBranch,
    AnchoredUnlessLocal,
    NodeStore,
    Prime,
    Anchor,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ToolsTelemetry {
    pub restore: bool,
    pub save: bool,
    pub saved_key: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrimFamily {
    Target,
    Sources,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepScope {
    AllPullRequests,
    ClosedPullRequest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BaseExpiry {
    Never,
    OnDefaultBranch,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrepareLocks {
    All,
    Only(Vec<RootSlug>),
}

/// Stage 0 checks run before the work jobs. `CheckFormat` and `CheckLocked` run
/// the direct cargo checks; `CheckMetadata` runs the repository metadata check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HelperCommand {
    Plan,
    PlanFull,
    CheckMetadata,
    CheckFormat,
    CheckLocked,
    Restored(BaseExpiry),
    InputsAudit,
}

pub const CACHE_CHECK: &str = "Cache";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CacheVerdict {
    FailsStep,
    PublishesCheck {
        producers: Vec<crate::ids::JobId>,
        own_status: bool,
    },
}
