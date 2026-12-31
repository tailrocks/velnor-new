// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::budget_mode::SelectionName;
use crate::cache::{CacheKey, CacheRoot};
use crate::helper::HelperRelease;
use crate::ids::{JobId, PackageName, RepoPath, RootSlug};
use crate::lint::LintCommand;
use crate::plan::{CargoCommand, PrRun};
use crate::plan_gate::{FetchedManifest, PlanFrom};
use crate::verdict::VerdictSpec;

mod group_upload;
mod step_options;
pub use group_upload::GroupUpload;
pub use step_options::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputsCli {
    PerRoot,
    Batched,
}
/// What `cache decide` finds in `VELNOR_REPOSITORY_PRIVATE`: nothing set (helpers before the
/// variable), an empty string, or the answer of the repository privacy step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrivateVerdict {
    Unset,
    Cleared,
    Checked,
}

pub const BUDGET_JOB: &str = "rust-budget";

/// Stage 0 fail-fast checks run before the work jobs: cargo fmt and the lockfile
/// check. Metadata checking uses `HelperCommand::CheckMetadata`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreflightCommand {
    Format,
    Locked,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StepKind {
    Checkout {
        depth: u32,
        sparse: Option<Vec<String>>,
    },
    InstallTools {
        only: Option<String>,
    },
    InstallMise,
    InstallMiseIsolated,
    Lint(LintCommand),
    CacheRestore(CacheKey),
    /// A `lookup-only` read of a cache entry: it reports whether the entry exists and never downloads it.
    CacheLookup(CacheKey),
    CacheSave(CacheKey),
    RestoredTargets {
        expiry: BaseExpiry,
        targets: Vec<RepoPath>,
        own_target: Option<RepoPath>,
        cli: InputsCli,
    },
    SourcesLocks(Vec<RepoPath>),
    SourcesFetch {
        lane: RootSlug,
        position: usize,
    },
    SourcesFetchAll {
        lane: RootSlug,
        manifests: Vec<RepoPath>,
    },
    CacheDecide {
        manifests: Vec<RepoPath>,
        target: RepoPath,
        archive: Option<RepoPath>,
        cli: InputsCli,
        budget_bytes: u64,
        verdicts: Option<PlanFrom>,
        private: PrivateVerdict,
        sources_restore: Option<RootSlug>,
    },
    PublicSources {
        manifests: Vec<RepoPath>,
        selected: Vec<RootSlug>,
        fails_on_private: bool,
    },
    CacheResult(Vec<(JobId, TrimFamily)>),
    CacheVerify {
        lane: JobId,
        family: TrimFamily,
    },
    CacheTrim {
        lane: JobId,
        family: TrimFamily,
    },
    DeltaPrepare(CacheRoot),
    DeltaApply(CacheRoot),
    DeltaStage(CacheRoot, Vec<PackageName>),
    CacheBudget(u64),
    CachePurgePrivate,
    CacheSweep(SweepScope),
    RustComponents(Vec<String>),
    RustTargets(Vec<String>),
    UploadArchive {
        name: String,
        file: RepoPath,
    },
    UploadGroupArtifact(GroupUpload),
    InputsReadsExport {
        root: Option<RepoPath>,
        output: RepoPath,
    },
    UploadInputsReads {
        name: String,
        file: RepoPath,
    },
    DownloadInputsReads {
        lint_job: JobId,
        directory: Option<RepoPath>,
        file: RepoPath,
    },
    DownloadArchive {
        name: String,
        into: Option<RepoPath>,
    },
    Cargo(CargoCommand),
    Preflight(PreflightCommand),
    Helper(HelperCommand),
    Prepare(PrepareLocks),
    ToolsComponents,
    InputsAuditRoot(Option<RepoPath>),
    InputsAuditRootWithLintReads {
        lint_job: JobId,
        directory: Option<RepoPath>,
        file: RepoPath,
    },
    InputsSave {
        target: RepoPath,
        cli: InputsCli,
    },
    InputsRestore {
        roots: Vec<(RepoPath, RepoPath)>,
        cli: InputsCli,
    },
    TestGroupsCheck(Vec<GroupFilter>),
    CratesMirror(crate::repo::CratesMirror),
    RepositoryPrivacy,
    PrivateCheck,
    PrivateToken {
        sources: crate::repo::PrivateSources,
        cached: Vec<crate::ids::RootSlug>,
    },
    PrivateFetch {
        manifests: Vec<FetchedManifest>,
        cached: Vec<crate::ids::RootSlug>,
        filled: Vec<RepoPath>,
        listed: bool,
        anonymous: bool,
        rust_toolchain: Option<String>,
    },
    Handoff(crate::handoff::HandoffStep),
    ReleaseAssets {
        assets: Vec<crate::release_asset::ReleaseAsset>,
        part: crate::release_asset::ReleaseAssetPart,
    },
    /// Fetches the `RustSec` advisory DB for each distinct cargo-deny config, so that the
    /// `--offline` deny check finds it. It runs before any private token exists.
    AdvisoryFetch {
        configs: Vec<Option<RepoPath>>,
    },
    MbxRemote {
        from_pin: bool,
    },
    MbxPin,
    MbxPrivate,
    MbxGrant,
    MbxRedeem,
    MbxOutDirs,
    MbxStore,
    ToolsLocal(ToolsLocalVerb, crate::ToolsAnchor),
    TestSetup {
        name: String,
        run: String,
        before_build: bool,
        offline_after_private_fetch: bool,
    },
    GeneratorCheck {
        from_source: bool,
    },
    InstallGenerator(HelperRelease),
    InstallHelper(HelperRelease),
    FailWhenANeedFailed,
    SayDraftFailed,
    FailOnDraftRun,
    ClearRunLabel,
    WakeImage,
    CarryRequiredVerdict(String),
    RecordPullRequest {
        carried: PrRun,
    },
    Verdict {
        spec: VerdictSpec,
        needs_max_bytes: usize,
    },
    UploadCargoLog,
    ReportCaches {
        caches: Vec<CacheKey>,
        saved: Vec<CacheKey>,
        nextest_artifacts: bool,
        node_tools: ToolsTelemetry,
        saved_keys: bool,
        not_generated: Option<String>,
        unsuppressed: Vec<CacheKey>,
    },
    UploadMetrics,
    DownloadMetrics(CacheVerdict),
    CheckMetrics {
        needs_max_bytes: usize,
        trusted_api: bool,
        verdict: CacheVerdict,
    },
    Ansible {
        name: String,
        run: String,
    },
    Budget {
        last: usize,
        selection: Option<SelectionName>,
        required_check: Option<String>,
    },
    MergeGroupPassed {
        required: String,
    },
    Reuse(crate::ReuseStep),
    MergeQueueCheck,
}

impl StepKind {
    #[must_use]
    pub const fn runs_cargo(&self) -> bool {
        matches!(
            self,
            Self::Cargo(_) | Self::GeneratorCheck { from_source: true }
        )
    }

    #[must_use]
    pub const fn feeds_build(&self) -> bool {
        matches!(
            self,
            Self::TestSetup {
                before_build: true,
                ..
            } | Self::ReleaseAssets { .. }
        )
    }

    #[must_use]
    pub const fn is_check(&self) -> bool {
        match self {
            Self::TestSetup { .. }
            | Self::AdvisoryFetch { .. }
            | Self::ReleaseAssets { .. }
            | Self::Preflight(_) => true,
            Self::Cargo(command) => !command.is_target_build(),
            Self::Checkout { .. }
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
            | Self::PrivateToken { .. }
            | Self::PrivateFetch { .. }
            | Self::Handoff(_)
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

    /// Whether the step saves to the Actions cache service, which `cache-mode: read` denies. The
    /// trim steps delete over the REST API with the job token, which the mode does not gate, and
    /// the node-local stores and the scope-cache directory are not the service.
    #[must_use]
    pub fn saves_to_cache_service(&self) -> bool {
        matches!(
            self,
            Self::CacheSave(_)
                | Self::MbxRemote { .. }
                | Self::ToolsLocal(
                    ToolsLocalVerb::AnchorSave | ToolsLocalVerb::AnchorSaveAttempt,
                    _
                )
        )
    }
}

#[path = "steps_secret.rs"]
mod secret;
