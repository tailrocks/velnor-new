// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use crate::budget_mode::{ModeBudget, Selection};
use crate::hosted::HostedRunners;
use crate::ids::{PackageName, PathGlob, RepoPath, RootSlug, RunnerLabel, TargetName};
use crate::lint::LintJob;
use crate::mbx::MbxMode;
use crate::os::Os;
use crate::plan::cron::CronExpr;
use crate::policy_table::PolicyTable;
pub use crate::public_sources::{GitRepository, PublicSources};
use crate::runner_refusal::RUNNER_X64;
use crate::shape::Shape;
use crate::test_lane::TestLane;

mod default;
mod labels;
mod v30;

#[expect(unreachable_pub, reason = "reachable through RustCiConfig fields")]
pub use v30::{BunConfig, GitleaksMode, Linker};

pub use crate::setup_phase::SetupPhase;
use crate::test_group::TestGroup;
use crate::trusted::TrustedRunners;
pub use labels::{CheckoutScope, SelfHostedPools};

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent boolean configuration keys on the repository config"
)]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustCiConfig {
    pub runner: RunnerLabel,
    pub os: Option<Os>,
    pub fork_runner: RunnerLabel,
    pub cleanup_runner: Option<RunnerLabel>,
    pub gate_runner: RunnerLabel,
    pub credential_runner: Option<RunnerLabel>,
    /// Labels declared `hosted = true`; every other runner is self-hosted and fenced.
    pub hosted_runners: HostedRunners,
    pub trusted_runners: TrustedRunners,
    pub crates_mirror: Option<CratesMirror>,
    pub private_sources: Option<PrivateSources>,
    pub public_sources: Option<PublicSources>,
    pub release_assets: Vec<crate::ReleaseAsset>,
    pub images: Vec<crate::ImageConfig>,
    pub mbx_store: MbxStore,
    pub docs_run: DocsRun,
    pub check_alone_run: DocsRun,
    pub timeout_minutes: u16,
    /// `[root_timeouts]`: the time limit of the jobs of one root, keyed by its folder (`None` is the
    /// repository root). A root without an entry keeps `timeout_minutes`.
    pub root_timeouts: BTreeMap<Option<RepoPath>, u16>,
    pub nested_target_dirs: Vec<RepoPath>,
    pub exclude: Vec<PathGlob>,
    pub non_inputs: Vec<PathGlob>,
    pub inputs: Vec<InputRule>,
    pub default_ignores: bool,
    pub shape: Option<Shape>,
    pub second_job_seconds: Option<u64>,
    pub required_check: String,
    pub nextest_harnesses: Vec<(PackageName, TargetName)>,
    pub default_branch: String,
    pub skip_draft_pull_requests: bool,
    pub pr_ci: PrCi,
    pub on_main: OnMain,
    pub full_run: FullRun,
    pub helper: Option<RepoPath>,
    pub ci_debuginfo: CiDebugInfo,
    pub cache_budget_bytes: u64,
    pub cache_check_blocks: bool,
    pub cache_debug: CacheDebug,
    pub mbx_remote: MbxRemote,
    pub mbx: MbxMode,
    /// The `[bun]` table with the `v30.0` soundness defaults.
    pub bun: BunConfig,
    /// `linker = "mold" | "wild"`; `None` lets the renderer pick `mold` on Linux self-hosted.
    pub linker: Option<Linker>,
    /// `gitleaks = "strict"`: the tree scan runs with `--ignore-gitleaks-allow`.
    pub gitleaks: GitleaksMode,
    /// `concurrency_cancel_pr`: cancelling superseded PR runs is mandatory, so this is always true.
    pub concurrency_cancel_pr: bool,
    /// Run `mbx prefetch` before Cargo when a remote `mbx-cache` is configured.
    pub mbx_prefetch: bool,
    /// Pass `mbx`'s cgroup-aware scheduler settings to every mbx job.
    pub mbx_scheduler: bool,
    pub push_after_merge_group: PushAfterMergeGroup,
    pub cancel_superseded_push: crate::CancelSupersededPush,
    pub reuse_pr_verdict: ReusePrVerdict,
    pub job_authority_routing: JobAuthorityRouting,
    pub test_setup: Vec<TestSetup>,
    pub check_configurations: Vec<crate::CheckConfigurations>,
    pub test_lanes: Vec<TestLane>,
    pub workspace_features: LaneFeatures,
    pub budget: Option<SpeedBudget>,
    pub lint: Vec<LintJob>,
    pub test_groups: Vec<TestGroup>,
    pub checkout: CheckoutScope,
    pub workspace_groups: Vec<WorkspaceGroup>,
    pub policy: Option<PolicyTable>,
    /// Hand-written workflows under `.github/workflows/` that `velnor-gen check` must not
    /// flag. `None` when the key is not written, so the helper gate can tell an absent key
    /// from an empty list.
    pub external_workflows: Option<Vec<RepoPath>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkspaceGroup {
    pub name: String,
    pub slug: RootSlug,
    pub gate: RootSlug,
    pub roots: Vec<RepoPath>,
}

impl WorkspaceGroup {
    #[must_use]
    pub fn target_dir(&self) -> RepoPath {
        RepoPath::new(format!("target-velnor/{}", self.name))
            .unwrap_or_else(|_| RepoPath::from_static("target"))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpeedBudget {
    pub pr_wall_seconds: u64,
    pub main_wall_seconds: u64,
    pub runner_seconds: u64,
    pub setup_seconds: u64,
    /// Limits of runs whose plan selected everything; a key the table leaves
    /// out takes the plain key above.
    pub full: ModeBudget,
    pub affected: ModeBudget,
    pub none: ModeBudget,
}

impl SpeedBudget {
    fn any_mode(&self, check: impl Fn(&ModeBudget) -> bool) -> bool {
        [&self.full, &self.affected, &self.none]
            .into_iter()
            .any(check)
    }

    #[must_use]
    pub fn enabled(&self) -> bool {
        let above = |limit: Option<u64>| limit.is_some_and(|seconds| seconds > 0);
        self.pr_wall_seconds > 0
            || self.main_wall_seconds > 0
            || self.runner_seconds > 0
            || self.setup_seconds > 0
            || self.any_mode(|mode| {
                above(mode.pr_wall_seconds)
                    || above(mode.main_wall_seconds)
                    || above(mode.runner_seconds)
                    || above(mode.setup_seconds)
            })
    }

    /// True when some per-mode table sets a limit.
    #[must_use]
    pub fn has_modes(&self) -> bool {
        self.any_mode(ModeBudget::is_set)
    }

    /// True when the pull request wall time is limited for some mode.
    #[must_use]
    pub fn limits_pull_request_wall(&self) -> bool {
        self.pr_wall_seconds > 0
            || self.any_mode(|mode| mode.pr_wall_seconds.is_some_and(|seconds| seconds > 0))
    }

    /// True when the default branch wall time is limited for some mode.
    #[must_use]
    pub fn limits_main_wall(&self) -> bool {
        self.main_wall_seconds > 0
            || self.any_mode(|mode| mode.main_wall_seconds.is_some_and(|seconds| seconds > 0))
    }

    /// The limits of runs of `mode`: each key the mode table leaves out takes
    /// the plain key. A run whose selection is unknown has the plain keys.
    #[must_use]
    pub fn for_mode(&self, mode: Option<Selection>) -> Self {
        let table = match mode {
            Some(Selection::Full) => self.full,
            Some(Selection::Affected) => self.affected,
            Some(Selection::Nothing) => self.none,
            None => ModeBudget::default(),
        };
        Self {
            pr_wall_seconds: table.pr_wall_seconds.unwrap_or(self.pr_wall_seconds),
            main_wall_seconds: table.main_wall_seconds.unwrap_or(self.main_wall_seconds),
            runner_seconds: table.runner_seconds.unwrap_or(self.runner_seconds),
            setup_seconds: table.setup_seconds.unwrap_or(self.setup_seconds),
            ..Self::default()
        }
    }

    #[must_use]
    pub fn wall_seconds(&self, pull_request: bool) -> u64 {
        if pull_request {
            self.pr_wall_seconds
        } else {
            self.main_wall_seconds
        }
    }
}

/// The cargo feature selection of a test lane: named features, every feature
/// (`all`), or the named features without the default ones (`no_default`).
/// `all` never comes with names, so a parsed lane is one of these three shapes.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct LaneFeatures {
    pub names: Vec<String>,
    pub all: bool,
    pub no_default: bool,
}

impl LaneFeatures {
    #[must_use]
    pub fn label(&self) -> String {
        let mut parts = Vec::new();
        if self.all {
            parts.push("all features".to_owned());
        }
        if self.no_default {
            parts.push("no default features".to_owned());
        }
        if !self.names.is_empty() {
            parts.push(format!("features: {}", self.names.join(",")));
        }
        parts.join(", ")
    }

    #[must_use]
    pub fn normalized(&self) -> Self {
        let mut names = self.names.clone();
        names.sort();
        Self {
            names,
            ..self.clone()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TestSetup {
    pub root: Option<RepoPath>,
    pub name: String,
    pub run: String,
    pub phase: Option<SetupPhase>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OnMain {
    Affected,
    Everything,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FullRun {
    Off,
    Hourly,
    Nightly,
    Weekly,
    Cron(CronExpr),
}

pub use crate::mbx::MbxRemote;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushAfterMergeGroup {
    Run,
    SkipWhenQueueRunPassed,
}

impl From<bool> for PushAfterMergeGroup {
    fn from(skip: bool) -> Self {
        if skip {
            Self::SkipWhenQueueRunPassed
        } else {
            Self::Run
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReusePrVerdict {
    Off,
    On,
}

impl From<bool> for ReusePrVerdict {
    fn from(reuse: bool) -> Self {
        if reuse { Self::On } else { Self::Off }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobAuthorityRouting {
    Off,
    On,
}

impl From<bool> for JobAuthorityRouting {
    fn from(route: bool) -> Self {
        if route { Self::On } else { Self::Off }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrCi {
    Always,
    Label,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CacheDebug {
    Off,
    On,
}

impl From<bool> for CacheDebug {
    fn from(on: bool) -> Self {
        if on { Self::On } else { Self::Off }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocsRun {
    Always,
    PostMerge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MbxStore {
    Private,
    Shared,
}

impl From<bool> for MbxStore {
    fn from(shared: bool) -> Self {
        if shared { Self::Shared } else { Self::Private }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CiDebugInfo {
    Full,
    LineTablesOnly,
    None,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InputRule {
    pub glob: PathGlob,
    pub packages: Vec<PackageName>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CratesMirror {
    pub runner: RunnerLabel,
    pub registry: String,
    pub cainfo: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PrivateSources {
    pub app_id: String,
    pub private_key: String,
    pub environment: Option<String>,
    pub signing_public_key: Option<String>,
    pub owner: String,
    pub repositories: Vec<String>,
    pub runner: Option<RunnerLabel>,
    pub hold: Option<bool>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PrivateHandoff<'a> {
    pub environment: &'a str,
    pub signing_public_key: &'a str,
}

impl PrivateSources {
    #[must_use]
    pub fn handoff(&self) -> Option<PrivateHandoff<'_>> {
        Some(PrivateHandoff {
            environment: self.environment.as_deref()?,
            signing_public_key: self.signing_public_key.as_deref()?,
        })
    }

    #[must_use]
    pub fn producer_runner(&self) -> RunnerLabel {
        self.runner
            .clone()
            .unwrap_or(RunnerLabel::from_static(RUNNER_X64))
    }

    #[must_use]
    pub fn requires_hosted_default_runner(&self) -> bool {
        self.handoff().is_some() && self.runner.is_none()
    }
}
