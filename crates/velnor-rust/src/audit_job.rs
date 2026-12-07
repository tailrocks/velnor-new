// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    CacheKey, CargoCommand, FullRun, HelperCommand, HelperRelease, Job, JobId, OnMain, RepoFacts,
    RootSlug, RustCiConfig, StepKind, When,
};

use crate::lane::{Lane, PLAN_JOB};
use crate::plan::{job, setup_units, step};
use crate::units::Unit;

pub(crate) const AUDIT_JOB: JobId = JobId::from_static("rust-inputs-audit");

const PER_ROOT_AUDIT_HELPER: (u64, u64, u64) = (0, 1, 102);
// helper-gate: first in tools-v0.1.117 via 9433bccbaa317039437f9a05c670c400529ad63b
const PULL_REQUEST_AUDIT_HELPER: (u64, u64, u64) = (0, 1, 117);

// helper-gate: first in tools-v0.1.116 via 3797db0eb5
const AUDIT_BEFORE_SAVES_HELPER: (u64, u64, u64) = (0, 1, 116);

const SEPARATE_AUDIT_CLIPPY_HELPER: (u64, u64, u64) = (0, 1, 126);

/// Helpers from this release audit one Cargo root, or one workspace group,
/// with `inputs audit --root`, so each lane audits what it built and no job
/// builds every workspace again.
pub(crate) fn audits_per_root(facts: &RepoFacts) -> bool {
    facts
        .helper
        .as_ref()
        .is_some_and(|release| release.version().at_least(PER_ROOT_AUDIT_HELPER))
}

fn pull_request_audit(helper: Option<&HelperRelease>) -> bool {
    helper.is_some_and(|release| release.version().at_least(PULL_REQUEST_AUDIT_HELPER))
}

pub(crate) fn audited_on_pull_requests(
    helper: Option<&HelperRelease>,
    config: &RustCiConfig,
) -> bool {
    matches!(
        audit_condition(helper, config),
        Some(When::FullAuditOrPullRequest | When::FullAuditOrPushOrPullRequest)
    )
}

pub(crate) fn audits_before_saves(facts: &RepoFacts) -> bool {
    facts
        .helper
        .as_ref()
        .is_some_and(|release| release.version().at_least(AUDIT_BEFORE_SAVES_HELPER))
}

pub(crate) fn audit_job(facts: &RepoFacts, units: &[Unit], jobs: &[Job]) -> Option<Job> {
    if audits_per_root(facts) {
        return None;
    }
    if facts.rust_roots.len() == 1 && !jobs.iter().any(|job| job.needs.contains(&AUDIT_JOB)) {
        return None;
    }
    let when = audit_when(facts)?;
    let lane = Lane {
        slug: RootSlug::from_static("inputs_audit"),
        plan: Some(PLAN_JOB),
        per_root: false,
        deltas: false,
    };
    let families: Vec<JobId> = units
        .iter()
        .map(|unit| target_family(facts, jobs, unit).unwrap_or(AUDIT_JOB))
        .collect();
    let mut steps = setup_units(facts, units, &lane, &families, &facts.config.runner);
    let audit_clippy = facts
        .helper
        .as_ref()
        .is_some_and(|release| release.version().at_least(SEPARATE_AUDIT_CLIPPY_HELPER));
    if audit_clippy {
        steps.extend(units.iter().flat_map(|unit| {
            unit.roots.iter().map(|root| {
                let mut inventory = lane.cargo(
                    facts,
                    CargoCommand::Clippy { extra: Vec::new() },
                    Some(root),
                );
                if unit.grouped {
                    inventory.directory = None;
                    inventory.manifest = Some(root.manifest.clone());
                    inventory.target_dir = Some(unit.target_dir.clone());
                }
                inventory.when = when;
                inventory.kind = StepKind::InputsClippy;
                inventory
            })
        }));
    }
    steps.extend(units.iter().flat_map(|unit| {
        unit.roots.iter().map(|root| {
            let mut build = lane.cargo(facts, CargoCommand::BuildAll, Some(root));
            if unit.grouped {
                build.directory = None;
                build.manifest = Some(root.manifest.clone());
                build.target_dir = Some(unit.target_dir.clone());
            }
            build
        })
    }));
    steps.push(step(StepKind::Helper(HelperCommand::InputsAudit)));
    Some(Job {
        when,
        pr: crate::plan::quick(facts),
        needs: vec![PLAN_JOB],
        steps,
        ..job(facts, AUDIT_JOB)
    })
}

/// The audit builds every target, so it restores, read-only, the target cache
/// of the last lane that saves this root (the one that builds the tests) and
/// starts warm instead of building cold.
fn target_family(facts: &RepoFacts, jobs: &[Job], unit: &Unit) -> Option<JobId> {
    let cache_root = unit.cache_root(facts);
    jobs.iter()
        .flat_map(|job| &job.steps)
        .filter_map(|step| match &step.kind {
            StepKind::CacheSave(CacheKey::Target { job, root, .. }) if *root == cache_root => {
                Some(job.clone())
            }
            _ => None,
        })
        .next_back()
}

#[derive(PartialEq, Eq)]
pub(crate) enum AuditLocation {
    Inline,
    Separate,
}

pub(crate) fn audit_when(facts: &RepoFacts) -> Option<When> {
    audit_condition(facts.helper.as_ref(), &facts.config)
}

fn audit_condition(helper: Option<&HelperRelease>, config: &RustCiConfig) -> Option<When> {
    if !crate::base_cache::saving_helper(helper) {
        return match (config.on_main, &config.full_run) {
            (OnMain::Everything, _) => Some(When::ScheduledOrPush),
            (OnMain::Affected, FullRun::Off) => None,
            (OnMain::Affected, _) => Some(When::Scheduled),
        };
    }
    Some(match (config.on_main, pull_request_audit(helper)) {
        (OnMain::Everything, false) => When::FullAuditOrPush,
        (OnMain::Everything, true) => When::FullAuditOrPushOrPullRequest,
        (OnMain::Affected, false) => When::FullAudit,
        (OnMain::Affected, true) => When::FullAuditOrPullRequest,
    })
}
