use std::collections::BTreeMap;

use super::{BunConfig, GitleaksMode};
use super::{
    CacheDebug, CheckoutScope, CiDebugInfo, DocsRun, FullRun, JobAuthorityRouting, LaneFeatures,
    MbxRemote, MbxStore, OnMain, PrCi, PushAfterMergeGroup, ReusePrVerdict, RustCiConfig,
};
use crate::CancelSupersededPush;
use crate::hosted::HostedRunners;
use crate::ids::RunnerLabel;
use crate::mbx::MbxMode;
use crate::release_runners::{ReleaseRunners, RunnerArch};
use crate::trusted::TrustedRunners;
impl Default for RustCiConfig {
    fn default() -> Self {
        Self::default_for(ReleaseRunners::Ubuntu2604)
    }
}

impl RustCiConfig {
    #[must_use]
    pub fn default_for(runners: ReleaseRunners) -> Self {
        let hosted = RunnerLabel::fallback(runners, RunnerArch::X64);
        Self {
            os: None,
            runner: hosted.clone(),
            fork_runner: hosted.clone(),
            cleanup_runner: None,
            gate_runner: hosted.clone(),
            credential_runner: None,
            hosted_runners: HostedRunners::new(vec![hosted]),
            trusted_runners: TrustedRunners::default(),
            crates_mirror: None,
            private_sources: None,
            public_sources: None,
            mbx_store: MbxStore::Private,
            docs_run: DocsRun::Always,
            check_alone_run: DocsRun::Always,
            timeout_minutes: 30,
            root_timeouts: BTreeMap::new(),
            nested_target_dirs: Vec::new(),
            exclude: Vec::new(),
            non_inputs: Vec::new(),
            inputs: Vec::new(),
            default_ignores: true,
            shape: None,
            second_job_seconds: None,
            required_check: "Required".to_owned(),
            nextest_harnesses: Vec::new(),
            default_branch: "main".to_owned(),
            skip_draft_pull_requests: false,
            pr_ci: PrCi::Always,
            on_main: OnMain::Affected,
            full_run: FullRun::Nightly,
            helper: None,
            ci_debuginfo: CiDebugInfo::LineTablesOnly,
            cache_budget_bytes: 8_000_000_000,
            cache_check_blocks: false,
            cache_debug: CacheDebug::Off,
            mbx_remote: MbxRemote::Off,
            mbx: MbxMode::Default,
            bun: BunConfig::default(),
            linker: None,
            gitleaks: GitleaksMode::Strict,
            concurrency_cancel_pr: true,
            mbx_prefetch: true,
            mbx_scheduler: true,
            push_after_merge_group: PushAfterMergeGroup::Run,
            cancel_superseded_push: CancelSupersededPush::Off,
            reuse_pr_verdict: ReusePrVerdict::Off,
            job_authority_routing: JobAuthorityRouting::Off,
            test_setup: Vec::new(),
            check_configurations: Vec::new(),
            test_lanes: Vec::new(),
            workspace_features: LaneFeatures::default(),
            budget: None,
            lint: Vec::new(),
            test_groups: Vec::new(),
            checkout: CheckoutScope::Full,
            workspace_groups: Vec::new(),
            policy: None,
            external_workflows: None,
            release_assets: Vec::new(),
            images: Vec::new(),
        }
    }
}
