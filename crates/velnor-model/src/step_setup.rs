// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::cache::CacheKey;
use crate::steps::{HelperCommand, StepKind};

impl StepKind {
    #[must_use]
    pub const fn is_trusted_setup(&self) -> bool {
        match self {
            Self::Checkout { .. }
            | Self::InstallHelper(_)
            | Self::PublicSources { .. }
            | Self::RepositoryPrivacy
            | Self::PrivateCheck
            | Self::Handoff(_)
            | Self::ReleaseAssets { .. }
            | Self::MbxRemote { .. }
            | Self::MbxPin
            | Self::MbxPrivate
            | Self::MbxGrant
            | Self::MbxRedeem
            | Self::MbxStore
            | Self::CratesMirror(_) => true,
            Self::Helper(command) => match command {
                HelperCommand::Plan => true,
                HelperCommand::PlanFull
                | HelperCommand::CheckMetadata
                | HelperCommand::CheckFormat
                | HelperCommand::CheckLocked
                | HelperCommand::Restored(_)
                | HelperCommand::InputsAudit => false,
            },
            Self::InstallTools { .. }
            | Self::InstallMise
            | Self::InstallMiseIsolated
            | Self::Lint(_)
            | Self::CacheRestore(_)
            | Self::CacheLookup(_)
            | Self::CacheSave(_)
            | Self::RestoredTargets { .. }
            | Self::SourcesLocks(_)
            | Self::SourcesFetch { .. }
            | Self::SourcesFetchAll { .. }
            | Self::CacheDecide { .. }
            | Self::CacheResult(_)
            | Self::CacheVerify { .. }
            | Self::CacheTrim { .. }
            | Self::DeltaPrepare(_)
            | Self::DeltaApply(_)
            | Self::DeltaStage(_, _)
            | Self::CacheBudget(_)
            | Self::CachePurgePrivate
            | Self::CacheSweep(_)
            | Self::RustComponents(_)
            | Self::RustTargets(_)
            | Self::UploadArchive { .. }
            | Self::UploadGroupArtifact(_)
            | Self::InputsReadsExport { .. }
            | Self::UploadInputsReads { .. }
            | Self::DownloadInputsReads { .. }
            | Self::DownloadArchive { .. }
            | Self::Cargo(_)
            | Self::Prepare(_)
            | Self::ToolsComponents
            | Self::InputsAuditRoot(_)
            | Self::InputsAuditRootWithLintReads { .. }
            | Self::InputsSave { .. }
            | Self::InputsRestore { .. }
            | Self::TestGroupsCheck(_)
            | Self::PrivateToken { .. }
            | Self::PrivateFetch { .. }
            | Self::AdvisoryFetch { .. }
            | Self::MbxOutDirs
            | Self::ToolsLocal(..)
            | Self::TestSetup { .. }
            | Self::GeneratorCheck { .. }
            | Self::InstallGenerator(_)
            | Self::FailWhenANeedFailed
            | Self::SayDraftFailed
            | Self::FailOnDraftRun
            | Self::ClearRunLabel
            | Self::WakeImage
            | Self::CarryRequiredVerdict(_)
            | Self::RecordPullRequest { .. }
            | Self::Verdict { .. }
            | Self::UploadCargoLog
            | Self::ReportCaches { .. }
            | Self::UploadMetrics
            | Self::DownloadMetrics(_)
            | Self::CheckMetrics { .. }
            | Self::Ansible { .. }
            | Self::Budget { .. }
            | Self::MergeGroupPassed { .. }
            | Self::Reuse(_)
            | Self::MergeQueueCheck => false,
        }
    }

    #[must_use]
    pub const fn is_tools_setup(&self) -> bool {
        matches!(
            self,
            Self::InstallTools { .. }
                | Self::InstallMise
                | Self::InstallMiseIsolated
                | Self::ToolsComponents
                | Self::RustComponents(_)
                | Self::RustTargets(_)
                | Self::ToolsLocal(..)
                | Self::CratesMirror(_)
                | Self::CacheRestore(CacheKey::Tools { .. })
                | Self::CacheLookup(CacheKey::Tools { .. })
                | Self::CacheSave(CacheKey::Tools { .. })
        )
    }
}
