// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use serde::Deserialize;
use std::collections::BTreeMap;

use velnor_model::{
    CiDebugInfo, GitRepository, InputRule, PackageName, PathGlob, ReleaseRunners, RepoPath,
    RunnerLabel, RustCiConfig, SpeedBudget,
};

use crate::config_ci::parse;
use crate::config_events::{docs_run, full_run_or, on_main};
use crate::config_external;
use crate::config_fork::PoolKeys;
use crate::config_glob::unsupported_glob;
use crate::config_harnesses::harnesses;
use crate::config_keys::KEYS;
use crate::config_pr_ci::parse as parse_pr_ci;
use crate::config_runner_cost::second_job_seconds;
use crate::config_test_lane::workspace_features;
use crate::config_trusted::resolve_declared;
use crate::error::{DetectError, Reason};
use crate::shape::parse_shape;
use crate::toml_file::table;
use nested_target_dirs::parse as nested_dirs;
use values::{checkout_scope, required_check, timeout};

mod nested_target_dirs;
mod values;

pub const CONFIG_PATH: RepoPath = RepoPath::from_static(".velnor/rust-ci.toml");

pub(crate) const TIMEOUT_RANGE: std::ops::RangeInclusive<u16> = 1..=360;

#[derive(Deserialize)]
pub(crate) struct RawConfig {
    sparse_checkout: Option<bool>,
    cache_check_blocks: Option<bool>,
    cache_debug: Option<bool>,
    pub(crate) cache: Option<crate::config_cache::RawCache>,

    ci: Option<crate::config_ci::RawCi>,
    runner: Option<String>,
    hosted: Option<bool>,
    os: Option<String>,
    fork_runner: Option<String>,
    self_hosted_only: Option<bool>,
    credential_runner: Option<String>,
    trusted_runner: Option<String>,
    cleanup_runner: Option<String>,
    gate_runner: Option<crate::config_gate::RawGate>,
    crates_mirror: Option<crate::config_mirror::RawCratesMirror>,
    private_sources: Option<crate::config_private::RawPrivateSources>,
    public_sources: Option<crate::config_public::RawPublicSources>,
    pub(crate) mbx_shared_store: Option<bool>,
    docs: Option<String>,
    check_alone: Option<String>,
    timeout_minutes: Option<u16>,
    #[serde(default)]
    root_timeouts: BTreeMap<String, u16>,
    #[serde(default)]
    exclude: Vec<String>,
    #[serde(default)]
    non_inputs: Vec<String>,
    #[serde(default)]
    nested_target_dirs: Vec<String>,
    #[serde(default)]
    inputs: Vec<RawInput>,
    default_ignores: Option<bool>,
    shape: Option<String>,
    runner_cost: Option<crate::config_runner_cost::RawRunnerCost>,
    required_check: Option<String>,
    #[serde(default)]
    nextest_harnesses: Vec<String>,
    default_branch: Option<String>,
    skip_draft_pull_requests: Option<bool>,
    pr_ci: Option<String>,
    on_main: Option<String>,
    full_run: Option<String>,
    helper: Option<crate::config_helper::RawHelper>,
    ci_debuginfo: Option<String>,
    cache_budget_bytes: Option<u64>,
    #[serde(default)]
    test_setup: Vec<crate::config_test_setup::RawTestSetup>,
    #[serde(default)]
    check_configurations: Vec<crate::config_check_configurations::RawCheckConfigurations>,
    #[serde(default)]
    release_assets: Vec<crate::config_release_assets::RawReleaseAsset>,
    #[serde(default)]
    lint: Vec<crate::config_lint::RawLint>,
    #[serde(default)]
    test_groups: Vec<crate::config_test_groups::RawTestGroup>,
    #[serde(default)]
    workspace_groups: Vec<crate::groups::RawGroup>,
    #[serde(default)]
    test_lane: Vec<crate::config_test_lane::RawTestLane>,
    #[serde(default)]
    workspace_features: Vec<String>,
    policy: Option<crate::config_policy::RawPolicy>,
    external_workflows: Option<Vec<String>>,
    #[serde(default)]
    image: Vec<crate::config_image::RawImage>,
    pub(crate) bun: Option<crate::config_v30::RawBun>,
    pub(crate) linker: Option<String>,
    pub(crate) mbx: Option<String>,
    pub(crate) mbx_remote: Option<String>,
    pub(crate) gitleaks: Option<String>,
    pub(crate) concurrency_cancel_pr: Option<bool>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawInput {
    glob: String,
    packages: Vec<String>,
}

fn raw_config(bytes: &[u8]) -> Result<(RawConfig, PoolKeys), Reason> {
    let table = table(bytes)?;
    if let Some(key) = table.keys().find(|key| !KEYS.contains(&key.as_str())) {
        return Err(Reason::UnknownKey(key.clone()));
    }
    let mut raw: RawConfig = table
        .try_into()
        .map_err(|error: toml::de::Error| Reason::Syntax(error.message().to_owned()))?;
    let pools = PoolKeys::new(
        (raw.fork_runner.take(), raw.credential_runner.take()),
        raw.self_hosted_only,
        raw.ci.as_ref(),
    );
    Ok((raw, pools))
}

pub(crate) fn parse_fields(
    bytes: &[u8],
    runners: ReleaseRunners,
) -> Result<RustCiConfig, DetectError> {
    let invalid = |reason| DetectError::invalid(&CONFIG_PATH, reason);
    let (mut raw, pools) = raw_config(bytes).map_err(invalid)?;
    let (mbx_remote, mbx_store, mbx) =
        crate::config_cache::mbx_settings_for(&raw).map_err(invalid)?;
    let v30 = crate::config_v30::take(&mut raw);
    let keys = raw.runner_keys();
    let defaults = RustCiConfig::default_for(runners);
    let limit = timeout(raw.timeout_minutes, defaults.timeout_minutes).map_err(invalid)?;
    let (non_inputs, inputs, shape) =
        rules_and_shape(raw.non_inputs, raw.inputs, raw.shape.as_deref()).map_err(invalid)?;
    let required_check =
        required_check(raw.required_check, defaults.required_check).map_err(invalid)?;
    let skip_draft_pull_requests = raw
        .skip_draft_pull_requests
        .unwrap_or(defaults.skip_draft_pull_requests);
    let pr_ci = parse_pr_ci(raw.pr_ci.as_deref(), skip_draft_pull_requests).map_err(invalid)?;
    let branch = crate::config_branch::default_branch(raw.default_branch, defaults.default_branch)
        .map_err(invalid)?;
    let on_main = on_main(raw.on_main.as_deref(), defaults.on_main).map_err(invalid)?;
    let full_run = full_run_or(raw.full_run, defaults.full_run).map_err(invalid)?;
    let helper = crate::config_helper::path(raw.helper).map_err(invalid)?;
    let test_setup = crate::config_test_setup::parse(raw.test_setup).map_err(invalid)?;
    let private_sources = crate::config_private::optional(raw.private_sources).map_err(invalid)?;
    let release_assets =
        crate::config_release_assets::parse(&raw.release_assets, private_sources.as_ref())
            .map_err(invalid)?;
    let test_groups = crate::config_test_groups::parse(raw.test_groups).map_err(invalid)?;
    let test_lanes = crate::config_test_lane::parse(raw.test_lane).map_err(invalid)?;
    let runner = runner(raw.runner.clone(), defaults.runner).map_err(invalid)?;
    let gate_declared = keys.gate_runner.is_some();
    let runners = resolve_declared(keys, &runner, pools, runners, (&test_groups, &test_lanes))
        .map_err(invalid)?;
    let mut config = RustCiConfig {
        workspace_groups: crate::groups::parse(raw.workspace_groups).map_err(invalid)?,
        policy: crate::config_policy::parse(raw.policy).map_err(invalid)?,
        external_workflows: config_external::parse(raw.external_workflows).map_err(invalid)?,
        budget: crate::config_budget::parse(bytes).map_err(invalid)?,
        cache_budget_bytes: crate::cache_budget::configured_budget(raw.cache_budget_bytes)
            .map_err(invalid)?,
        test_setup,
        check_configurations: crate::config_check_configurations::parse(raw.check_configurations)
            .map_err(invalid)?,
        checkout: checkout_scope(raw.sparse_checkout),
        lint: crate::config_lint::parse(raw.lint).map_err(invalid)?,
        test_groups,
        test_lanes,
        workspace_features: workspace_features(raw.workspace_features).map_err(invalid)?,
        cache_check_blocks: raw.cache_check_blocks.unwrap_or(false),
        cache_debug: raw.cache_debug.unwrap_or(false).into(),
        mbx_remote,
        mbx,
        bun: defaults.bun.clone(),
        linker: defaults.linker,
        gitleaks: defaults.gitleaks,
        concurrency_cancel_pr: defaults.concurrency_cancel_pr,
        mbx_prefetch: true,
        mbx_scheduler: true,
        reuse_pr_verdict: crate::config_ci::reuse_pr_verdict(raw.ci.as_ref()),
        job_authority_routing: crate::config_ci::job_authority_routing(raw.ci.as_ref()),
        cancel_superseded_push: crate::config_ci::cancel_superseded_push(raw.ci.as_ref()),
        push_after_merge_group: crate::config_ci::push_after_merge_group(raw.ci.as_ref()),
        crates_mirror: runners.crates_mirror,
        hosted_runners: runners.hosted,
        trusted_runners: runners.trusted,
        docs_run: docs_run("docs", raw.docs.as_deref()).map_err(invalid)?,
        check_alone_run: docs_run("check_alone", raw.check_alone.as_deref()).map_err(invalid)?,
        public_sources: crate::config_public::optional(raw.public_sources).map_err(invalid)?,
        private_sources,
        release_assets,
        images: crate::config_image::parse(raw.image).map_err(invalid)?,
        mbx_store,
        nextest_harnesses: harnesses(raw.nextest_harnesses).map_err(invalid)?,
        default_branch: branch,
        skip_draft_pull_requests,
        pr_ci,
        on_main,
        full_run,
        helper,
        shape,
        second_job_seconds: second_job_seconds(raw.runner_cost).map_err(invalid)?,
        ci_debuginfo: debuginfo(raw.ci_debuginfo.as_deref(), defaults.ci_debuginfo)
            .map_err(invalid)?,
        required_check,
        non_inputs,
        inputs,
        default_ignores: raw.default_ignores.unwrap_or(defaults.default_ignores),
        os: crate::config_os::root(raw.os.as_deref()).map_err(invalid)?,
        runner,
        cleanup_runner: runners.cleanup,
        gate_runner: runners.gate,
        fork_runner: runners.fork,
        credential_runner: runners.credential,
        timeout_minutes: limit,
        root_timeouts: crate::config_root_timeouts::parse(raw.root_timeouts).map_err(invalid)?,
        nested_target_dirs: nested_dirs(raw.nested_target_dirs).map_err(invalid)?,
        exclude: crate::config_exclude::excludes(raw.exclude).map_err(invalid)?,
    };
    crate::config_v30::apply(&v30, &mut config).map_err(invalid)?;
    crate::config_gate::checked(config, gate_declared).map_err(invalid)
}

pub(crate) fn runner(
    configured: Option<String>,
    default: RunnerLabel,
) -> Result<RunnerLabel, Reason> {
    let Some(label) = configured else {
        return Ok(default);
    };
    crate::config_runner::label("runner", label)
}

pub(crate) fn excluded(config: &RustCiConfig, path: &RepoPath) -> bool {
    config.exclude.iter().any(|entry| entry.matches(path))
}

type ParsedRules = (Vec<PathGlob>, Vec<InputRule>, Option<velnor_model::Shape>);

fn rules_and_shape(
    non_inputs: Vec<String>,
    inputs: Vec<RawInput>,
    shape: Option<&str>,
) -> Result<ParsedRules, Reason> {
    let (non_inputs, inputs) = rules(non_inputs, inputs)?;
    Ok((non_inputs, inputs, parse_shape(shape)?))
}

fn rules(
    non_inputs: Vec<String>,
    inputs: Vec<RawInput>,
) -> Result<(Vec<PathGlob>, Vec<InputRule>), Reason> {
    let non_inputs = non_inputs
        .into_iter()
        .map(|entry| rule_glob("non_inputs", entry))
        .collect::<Result<Vec<_>, _>>()?;
    let inputs = inputs
        .into_iter()
        .map(|input| {
            let glob = rule_glob("inputs", input.glob)?;
            let packages = input
                .packages
                .into_iter()
                .map(|package| {
                    PackageName::new(package.clone()).map_err(|_| Reason::InvalidValue {
                        key: "inputs.packages",
                        value: package,
                    })
                })
                .collect::<Result<Vec<_>, _>>()?;
            if packages.is_empty() {
                return Err(Reason::InvalidValue {
                    key: "inputs.packages",
                    value: glob.to_string(),
                });
            }
            Ok(InputRule { glob, packages })
        })
        .collect::<Result<Vec<_>, _>>()?;
    for non_input in &non_inputs {
        if let Some(input) = inputs.iter().find(|input| overlaps(non_input, &input.glob)) {
            return Err(Reason::OverlappingRules {
                non_input: non_input.clone(),
                input: input.glob.clone(),
            });
        }
    }
    Ok((non_inputs, inputs))
}

const ANY_SEGMENT: &str = "*";
const REST: &str = "**";

pub(crate) fn rule_glob(key: &'static str, entry: String) -> Result<PathGlob, Reason> {
    let invalid = |value: String| Reason::InvalidValue { key, value };
    unsupported_glob(key, &entry)?;
    let (segments, _) = shape(&entry);
    let grammatical = segments
        .iter()
        .all(|segment| *segment == ANY_SEGMENT || !segment.contains('*'));
    if !grammatical {
        return Err(invalid(entry));
    }
    PathGlob::new(entry.clone()).map_err(|_| invalid(entry))
}

fn shape(glob: &str) -> (Vec<&str>, bool) {
    let mut segments: Vec<&str> = glob.split('/').collect();
    let open = segments.len() > 1 && segments.last() == Some(&REST);
    if open {
        segments.pop();
    }
    (segments, open)
}

pub(crate) fn rule_matches(glob: &PathGlob, path: &RepoPath) -> bool {
    let (pattern, open) = shape(glob.as_str());
    let segments: Vec<&str> = path.as_str().split('/').collect();
    let length_fits = if open {
        segments.len() > pattern.len()
    } else {
        segments.len() == pattern.len()
    };
    length_fits
        && pattern
            .iter()
            .zip(&segments)
            .all(|(want, got)| want == got || *want == ANY_SEGMENT)
}

fn overlaps(left: &PathGlob, right: &PathGlob) -> bool {
    let (left, left_open) = shape(left.as_str());
    let (right, right_open) = shape(right.as_str());
    let agree = left
        .iter()
        .zip(&right)
        .all(|(a, b)| a == b || *a == ANY_SEGMENT || *b == ANY_SEGMENT);
    agree
        && match (left_open, right_open) {
            (true, true) => true,
            (true, false) => right.len() > left.len(),
            (false, true) => left.len() > right.len(),
            (false, false) => left.len() == right.len(),
        }
}

fn debuginfo(configured: Option<&str>, default: CiDebugInfo) -> Result<CiDebugInfo, Reason> {
    match configured {
        None => Ok(default),
        Some("full") => Ok(CiDebugInfo::Full),
        Some("line-tables-only") => Ok(CiDebugInfo::LineTablesOnly),
        Some("none") => Ok(CiDebugInfo::None),
        Some(other) => Err(Reason::InvalidValue {
            key: "ci_debuginfo",
            value: other.to_owned(),
        }),
    }
}

pub fn ci_debuginfo(
    files: &std::collections::BTreeMap<RepoPath, Vec<u8>>,
) -> Result<CiDebugInfo, DetectError> {
    files.get(&CONFIG_PATH).map_or_else(
        || Ok(RustCiConfig::default().ci_debuginfo),
        |bytes| parse(bytes, ReleaseRunners::Ubuntu2604).map(|config| config.ci_debuginfo),
    )
}

pub fn declared_public_sources(bytes: &[u8]) -> Result<Vec<GitRepository>, DetectError> {
    parse(bytes, ReleaseRunners::Ubuntu2604)
        .map(|config| config.public_sources.map_or_else(Vec::new, |s| s.git))
}

pub fn budget(bytes: &[u8]) -> Result<Option<SpeedBudget>, DetectError> {
    crate::config_budget::parse(bytes).map_err(|reason| DetectError::invalid(&CONFIG_PATH, reason))
}

impl RawConfig {
    fn runner_keys(&self) -> crate::config_trusted::RawRunnerKeys {
        crate::config_trusted::RawRunnerKeys {
            explicit_runner: self.runner.is_some(),
            hosted: self.hosted,
            trusted_runner: self.trusted_runner.clone(),
            cleanup_runner: self.cleanup_runner.clone(),
            gate_runner: self.gate_runner.clone(),
            crates_mirror: self.crates_mirror.clone(),
        }
    }
}
