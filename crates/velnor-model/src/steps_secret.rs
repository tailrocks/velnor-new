// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::StepKind;

impl StepKind {
    #[must_use]
    pub const fn carries_secret(&self) -> bool {
        match self {
            Self::ReleaseAssets { .. } | Self::PrivateToken { .. } | Self::Handoff(_) => true,
            Self::PrivateFetch { anonymous, .. } => !*anonymous,
            Self::TestSetup { .. }
            | Self::AdvisoryFetch { .. }
            | Self::Cargo(_)
            | Self::Preflight(_)
            | Self::Checkout { .. }
            | Self::InstallTools { .. }
            | Self::InstallMise { .. }
            | Self::InstallMiseIsolated
            | Self::Lint(_)
            | Self::CacheRestore(_)
            | Self::CacheSave(_)
            | Self::RestoredTargets { .. }
            | Self::SourcesLocks(_)
            | Self::SourcesFetch { .. }
            | Self::SourcesFetchAll { .. }
            | Self::CacheLookup(_)
            | Self::CacheDecide { .. }
            | Self::PublicSources { .. }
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
            | Self::UploadGroupArtifact { .. }
            | Self::InputsReadsExport { .. }
            | Self::UploadInputsReads { .. }
            | Self::DownloadInputsReads { .. }
            | Self::DownloadArchive { .. }
            | Self::Helper(_)
            | Self::Prepare(_)
            | Self::ToolsComponents
            | Self::InputsAuditRoot(_)
            | Self::InputsAuditRootWithLintReads { .. }
            | Self::InputsSave { .. }
            | Self::InputsRestore { .. }
            | Self::TestGroupsCheck(_)
            | Self::CratesMirror(_)
            | Self::RepositoryPrivacy
            | Self::PrivateCheck
            | Self::MbxRemote { .. }
            | Self::MbxPin
            | Self::MbxPrivate
            | Self::MbxGrant
            | Self::MbxRedeem
            | Self::MbxOutDirs
            | Self::MbxStore { .. }
            | Self::ToolsLocal(..)
            | Self::GeneratorCheck { .. }
            | Self::InstallGenerator(_)
            | Self::InstallHelper(_)
            | Self::FailWhenANeedFailed { .. }
            | Self::SayDraftFailed { .. }
            | Self::FailOnDraftRun { .. }
            | Self::ClearRunLabel { .. }
            | Self::WakeImage
            | Self::CarryRequiredVerdict(_)
            | Self::RecordPullRequest { .. }
            | Self::Verdict { .. }
            | Self::UploadCargoLog { .. }
            | Self::ReportCaches { .. }
            | Self::UploadMetrics { .. }
            | Self::DownloadMetrics { .. }
            | Self::CheckMetrics { .. }
            | Self::Budget { .. }
            | Self::MergeGroupPassed { .. }
            | Self::Reuse(_)
            | Self::MergeQueueCheck { .. }
            | Self::Ansible { .. } => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::handoff::HandoffStep;

    use super::StepKind;

    #[test]
    fn a_handoff_step_carries_a_secret_and_a_privacy_check_does_not() {
        assert!(StepKind::Handoff(HandoffStep::Key).carries_secret());
        assert!(StepKind::Handoff(HandoffStep::Keygen).carries_secret());
        assert!(!StepKind::PrivateCheck.carries_secret());
        assert!(!StepKind::RepositoryPrivacy.carries_secret());
    }
}
