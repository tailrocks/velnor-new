// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use crate::budget_mode::SelectionName;
use crate::cargo_build::BuildRecord;
#[path = "cron.rs"]
pub(crate) mod cron;
pub use self::cron::CronExpr;
use crate::hosted::HostedRunners;
use crate::ids::{JobId, PackageName, RepoPath, RootSlug, RunnerLabel, TargetName};
use crate::plan_gate::{Gate, GateNeed, PlanFrom};
use crate::repo::{DenyCheck, LaneFeatures, TargetKind};
use crate::setup_phase::SetupOrder;
use crate::steps::{StepKind, VerifiedSave};
use crate::test_group::NoTests;
use crate::trusted::TrustedRunners;

mod filter;
pub use filter::FilterRef;

pub const LINT_STEP: &str = "Lint";
pub const TEST_STEP: &str = "Test";
pub const BUILD_TESTS_STEP: &str = "Build the tests";
pub const TESTS_RUN_OUTPUT: &str = "tests_run";
/// Whether the test step built the test binaries: `true` once nextest got past the build.
pub const BUILT_OUTPUT: &str = "built";
pub const TESTS_LISTED_OUTPUT: &str = "tests_listed";
pub const TESTS_IGNORED_OUTPUT: &str = "tests_ignored";
pub const TESTS_BY_PACKAGE_OUTPUT: &str = "tests_by_package";
pub const EMPTY_PACKAGE_MAP: &str = "{}";
pub const MERGE_GROUP_STEP: &str = "merge_group";
pub const MERGE_GROUP_SKIP_OUTPUT: &str = "skip_push";
pub const MERGE_GROUP_JOB: &str = "rust-merge-group";
pub const REUSE_STEP: &str = "verdict_reuse";
pub const REUSE_OUTPUT: &str = "reuse";
pub const REUSE_RUN_OUTPUT: &str = "reuse_run";
pub const REUSE_RUN_MAX_BYTES: usize =
    "https://github.com".len() + 1 + 39 + 1 + 100 + "/actions/runs/".len() + 20;
pub const REUSED_OUTPUT: &str = "reused";
pub const TOOLS_ANCHOR_OUTPUT: &str = "tools_anchor";
pub const TOOLS_ANCHOR_KEY_OUTPUT: &str = "tools_anchor_key";
pub const TOOLS_ANCHOR_DIGEST_BYTES: usize = 64;
pub const CACHE_KEY_MAX_UNITS: usize = 512;
pub const JSON_UNIT_MAX_BYTES: usize = 6;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkflowPlan {
    pub name: String,
    pub triggers: Triggers,
    pub concurrency: Concurrency,
    pub permissions: Permissions,
    pub fork_runner: RunnerLabel,
    pub hosted_runners: HostedRunners,
    pub trusted_runners: TrustedRunners,
    pub routing: crate::Routing,
    /// The validated mbx 2.7.1 linker selector on Linux self-hosted runners
    /// (`rust-lld` by default); `None` on GitHub-hosted runners.
    pub mbx_linker: Option<String>,
    /// Run `mbx prefetch` before Cargo when a remote `mbx-cache` is configured.
    pub mbx_prefetch: bool,
    /// Pass `mbx`'s cgroup-aware scheduler settings to every mbx job.
    pub mbx_scheduler: bool,
    /// Job-level env of a Bun/TS job (`TSRS_FAST=0`, `OXLINT_THREADS`, `RAYON_NUM_THREADS`).
    pub bun_env: Vec<(String, String)>,
    /// `--parallel` / `--max-concurrency` of `bun test`.
    pub bun_test_parallel: u16,
    pub jobs: Vec<Job>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Triggers {
    pub pull_request: Vec<PullRequestType>,
    pub push_branch: Option<String>,
    pub merge_group: bool,
    pub schedule: Option<CronExpr>,
    pub workflow_dispatch: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullRequestType {
    Opened,
    Synchronize,
    Reopened,
    ReadyForReview,
    Edited,
    ConvertedToDraft,
    Labeled,
    Closed,
}

impl PullRequestType {
    pub const ALL: [Self; 5] = [
        Self::Opened,
        Self::Synchronize,
        Self::Reopened,
        Self::ReadyForReview,
        Self::Edited,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Concurrency {
    pub pull_requests: PullRequestCancel,
    pub push: crate::CancelSupersededPush,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PullRequestCancel {
    OlderRuns,
    OlderRunsExceptUnrelatedLabels,
}

pub use crate::permission::{Access, PermissionScope, Permissions};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub id: JobId,
    pub name: Option<String>,
    pub comment: Option<String>,
    pub needs: Vec<JobId>,
    pub when: When,
    pub pr: PrRun,
    pub runs_on: RunnerLabel,
    pub permissions: Permissions,
    pub timeout_minutes: u16,
    pub gate: Option<Gate>,
    pub skip_after_merge_group: Option<PlanFrom>,
    pub reuse: Option<crate::Reuse>,
    pub plan_outputs: Vec<(RootSlug, GateNeed)>,
    pub group_outputs: Vec<(RootSlug, JobId)>,
    pub reports_ignored: bool,
    pub build_record: BuildRecord,
    pub chained_saves: bool,
    pub anchor_key_output: bool,
    pub mbx_stats: crate::MbxStats,
    /// Titles the job with the selection of the run, read from the plan outputs.
    pub selection_name: Option<SelectionName>,
    pub machine: Option<RunnerLabel>,
    pub producer: Option<crate::PrivateProducer>,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Step {
    pub kind: StepKind,
    pub directory: Option<RepoPath>,
    pub manifest: Option<RepoPath>,
    pub features: LaneFeatures,
    pub target_dir: Option<RepoPath>,
    pub when: When,
    pub skip_after_merge_group: Option<PlanFrom>,
    pub reuse: Option<crate::Reuse>,
    pub skip_when_cold: bool,
    pub private_repo: bool,
    pub pr: PrRun,
    pub gate: Option<Gate>,
    pub any_gate: Vec<Gate>,
    pub reads: Option<PlanRef>,
    /// Skipped on a self-hosted runner, so that the step runs only on a GitHub-hosted one.
    pub hosted_only: bool,
    /// Set on the `[[test_setup]]` steps and on the steps after them: they are skipped
    /// when a setup step before them failed or was cancelled.
    pub setup_order: SetupOrder,
    pub timeout_minutes: Option<u16>,
}

pub const CI_RUN_LABEL: &str = "ci:run";
pub const CI_AUTO_LABEL: &str = "ci:auto";
pub const CARRY_VERDICT_STEP: &str = "Carry the verdict of the last finished Required run";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum PrRun {
    #[default]
    Always,
    Ready,
    Quick,
    Related,
    CacheVerdictSetup,
    Ignored,
    NotCarried,
    NotCarriedReady,
    Carried,
    RequestedOrIgnored,
    Requested,
    Unrequested,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlanRef {
    pub slug: RootSlug,
    pub from: PlanFrom,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum When {
    #[default]
    Success,
    NotCancelled,
    NotCancelledPostMerge,
    NotCancelledVerifiedTools,
    NotCancelledPostMergeVerifiedTools,
    FetchSourcesVerifiedTools,
    Finalizer,
    Folded,
    FoldedVerifiedTools,
    FinalizerAfterProducer,
    ForkPullRequestAfterProducer,
    Always,
    PublishesCheck,
    PublishesCheckBeforeMerge,
    PreparesCacheVerdict,
    Scheduled,
    ScheduledOrPush,
    DefaultBranchPush,
    /// A job that runs on a push to the default branch once the jobs it needs
    /// succeeded, also when an ancestor of those jobs was skipped, and never in
    /// a cancelled run.
    DefaultBranchPushAfterNeeds,
    /// Like `DefaultBranchPushAfterNeeds`, and on the schedule.
    ScheduledOrDefaultBranchPushAfterNeeds,
    CacheDebug,
    SaveToolsOnDefaultBranch,
    RestoreToolsUnlessLocal,
    SaveToolsUnlessLocal,
    /// On a trusted saving run, when the node store already served the tools: looks the network entry up.
    LookupToolsOnNodeHit,
    PrimeToolsFromNetwork,
    /// A tools save of a job whose restore is verified: it also waits for the tools to equal
    /// the anchor that the trusted run recorded.
    SaveVerifiedTools(VerifiedSave),
    SaveBase,
    SaveBaseDecided,
    SaveSources,
    FetchSources,
    FullAudit,
    FullAuditOrPush,
    FullAuditOrPullRequest,
    FullAuditOrPushOrPullRequest,
    PullRequest,
    SaveDelta,
    SaveDeltaDecided,
    BaseExpired,
    SavingRun,
    ClearRunLabel,
    ClosedPullRequest,
    Failure,
}

impl When {
    #[must_use]
    pub const fn after_verified_tools(self) -> Self {
        match self {
            Self::NotCancelled => Self::NotCancelledVerifiedTools,
            Self::NotCancelledPostMerge => Self::NotCancelledPostMergeVerifiedTools,
            Self::FetchSources => Self::FetchSourcesVerifiedTools,
            Self::Folded => Self::FoldedVerifiedTools,
            other => other,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CargoCommand {
    FmtCheck,
    Clippy {
        extra: Vec<String>,
    },
    CheckAlone {
        package: PackageName,
    },
    BuildBinary {
        package: PackageName,
        binary: TargetName,
    },
    BuildAll,
    NextestBuild,
    NextestRun {
        filter: FilterRef,
        ci_profile: bool,
        /// `[profile.ci]` declares a `default-filter`: honor it instead of `--ignore-default-filter` (V7).
        ci_default_filter: bool,
    },
    NextestFeatures {
        features: LaneFeatures,
        packages: Vec<PackageName>,
        filter: FilterRef,
        ci_profile: bool,
        ci_default_filter: bool,
        reports: bool,
    },
    ClippyFeatures {
        features: LaneFeatures,
    },
    DocFeatures {
        features: LaneFeatures,
    },
    LaneGuard {
        features: LaneFeatures,
        packages: Vec<PackageName>,
        filter: String,
        exclusive: bool,
        except: Vec<String>,
    },
    NextestArchive {
        file: RepoPath,
    },
    NextestRunArchive {
        file: RepoPath,
        filter: FilterRef,
        threads: Option<u16>,
        partition: Option<(u16, u16)>,
        ci_profile: bool,
        ci_default_filter: bool,
        no_tests: NoTests,
    },
    TestTarget {
        package: PackageName,
        target: TargetName,
        kind: TargetKind,
        features: Vec<String>,
    },
    Doctest,
    Doc,
    Deny {
        manifest: RepoPath,
        config: Option<RepoPath>,
        checks: Option<Vec<DenyCheck>>,
    },
    Machete,
}

impl CargoCommand {
    #[must_use]
    pub fn builds(&self) -> bool {
        !matches!(
            self,
            Self::FmtCheck | Self::Deny { .. } | Self::Machete | Self::NextestRunArchive { .. }
        )
    }

    #[must_use]
    pub const fn reports_tests(&self) -> bool {
        matches!(
            self,
            Self::NextestRun { .. }
                | Self::NextestRunArchive { .. }
                | Self::NextestFeatures { reports: true, .. }
        )
    }

    #[must_use]
    pub fn plan_values(&self) -> &'static [GateNeed] {
        match self {
            Self::NextestRun { .. }
            | Self::NextestFeatures { .. }
            | Self::NextestRunArchive { .. } => &[GateNeed::TestFilter],
            Self::Doctest => &[GateNeed::DoctestsKnown],
            _ => &[],
        }
    }
}
impl Job {
    #[must_use]
    pub fn needs_merge_group_lookup(&self) -> bool {
        self.needs
            .iter()
            .any(|need| need.as_str() == MERGE_GROUP_JOB)
    }
    #[must_use]
    pub fn has_skip_push_output(&self) -> bool {
        self.needs_merge_group_lookup()
            || self
                .steps
                .iter()
                .any(|step| matches!(step.kind, StepKind::MergeGroupPassed { .. }))
    }
}
impl WorkflowPlan {
    #[must_use]
    pub fn follows_merge_group_lookup(&self, job: &Job) -> bool {
        let mut seen = BTreeSet::new();
        let mut pending: Vec<&JobId> = job.needs.iter().collect();
        while let Some(id) = pending.pop() {
            if id.as_str() == MERGE_GROUP_JOB {
                return true;
            }
            if seen.insert(id) {
                pending.extend(
                    self.jobs
                        .iter()
                        .filter(|other| &other.id == id)
                        .flat_map(|other| other.needs.iter()),
                );
            }
        }
        false
    }
}
