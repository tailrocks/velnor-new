// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod advice;
pub mod cli;
mod delta_cache;
mod drifts;
mod entry;
mod error;
mod external;
mod helper_gate;
mod homebrew;
mod image;
mod image_error;
pub mod io;
mod job_authority;
mod key_gates;
mod mise_version;
mod plan_render;
mod release;
mod reusable;
mod tag;
mod workflow_triggers;

pub use crate::release::{release_ruleset, release_ruleset_drift};
pub use advice::{NO_FULL_RUN_NOTE, SPARSE_SUGGESTION_BYTES, notes, sparse_note, suggest_groups};
pub use drifts::{Drift, drift};
pub use entry::{build_commit, expected_files, generated_files, generated_with_notes};
pub use error::{ExternalWorkflowError, GenerateError, PrivateSourcesRefusal};
pub use external::external_skips;
pub use helper_gate::require_compatible;
pub use homebrew::TAP_HELPER;
pub use image_error::ImageError;
pub use job_authority::{
    Identity as JobAuthorityIdentity, JobAuthorityError, identity_of as job_authority_identity,
    workflows as job_authority_workflows,
};
pub use key_gates::{ConfigFile, KeyGate, check_config_keys, key_gates, required_helper};
pub use release::MACHO_HELPER;
pub use tag::check_tag;
pub use velnor_rust::UBUNTU_2604_HELPER;
pub use velnor_workflows::HELPER_COMMANDS;

use std::collections::BTreeMap;
use std::io::Write;

use velnor_model::{RepoPath, RepoView};
use velnor_rust::{detect, source_roots_over_limit};

use crate::plan_render::plan_and_render;

pub const COMPATIBLE_HELPER_SERIES: (u64, u64) = (0, 1);
pub const HELPER_MINIMUM: (u64, u64, u64) = (0, 1, 81);
pub const TAG_PUSH_HELPER: (u64, u64, u64) = (0, 1, 98);
pub const BUDGET_HELPER: (u64, u64, u64) = (0, 1, 92);
/// The first release whose `velnor-ci` accepts the `test_lane` key (and runs `lane-guard`).
pub const TEST_LANE_HELPER: (u64, u64, u64) = (0, 1, 93);
/// The first release whose `velnor-ci` accepts `job` in a `[[test_lane]]` table.
// helper-gate: first in tools-v0.1.107 via 9d5c60385d
pub const TEST_LANE_JOB_HELPER: (u64, u64, u64) = (0, 1, 107);
pub const SPARSE_HINT_HELPER: (u64, u64, u64) = (0, 1, 103);
// helper-gate: first in tools-v0.1.125 via b4b3f10d8d
pub const CLEANUP_RUNNER_HELPER: (u64, u64, u64) = (0, 1, 125);

pub fn expected_with_notes(
    view: &RepoView,
) -> Result<(BTreeMap<RepoPath, String>, Vec<String>), GenerateError> {
    expected_over(view, &BTreeMap::new())
}

pub fn expected_over(
    view: &RepoView,
    on_disk: &BTreeMap<RepoPath, Vec<u8>>,
) -> Result<(BTreeMap<RepoPath, String>, Vec<String>), GenerateError> {
    let facts = detect(view)?;
    let excluded = velnor_rust::excluded_lock_findings(view)?;
    if let Some(finding) = excluded.iter().find(|finding| finding.refusal) {
        return Err(GenerateError::ExcludedLockRun(finding.clone()));
    }
    let helper = helper_gate::pinned_helper(view, &facts)?;
    helper_gate::check_stack_tools(view, &facts)?;
    if let Some(roots) = source_roots_over_limit(&facts) {
        return Err(GenerateError::TooManySourceRoots(roots));
    }
    let mise = mise_version::read(view)?;
    let (mut plan, mut files, budget_notes) = plan_and_render(view, &facts, mise)?;
    let listed = plan_render::routed(view, &facts, &mut plan, &mut files, mise)?;
    let release_notes = if let Some(helper) = helper {
        let cleanup_runner =
            plan_render::cleanup_runner(&plan, helper, facts.config.cleanup_runner.as_ref())?;
        let reusable = reusable::reusable_workflows(
            view,
            helper,
            &plan,
            facts
                .config
                .private_sources
                .as_ref()
                .is_some_and(|sources| sources.handoff().is_some()),
            cleanup_runner.as_ref(),
            &listed,
        )?;
        files.extend(reusable);
        if let Some(runner) = &cleanup_runner
            && let Some(cleanup) = velnor_render::delta_cleanup(helper, &plan.name, runner)
        {
            files.insert(velnor_render::DELTA_CLEANUP_PATH, cleanup);
        }
        let (release, release_notes) =
            release::release_workflow(view, &facts, helper, &files, mise)?;
        files.extend(release);
        files.extend(homebrew::homebrew_workflow(
            view, helper, &files, on_disk, mise,
        )?);
        files.extend(image::image_workflow(view, &facts, helper, &files, mise)?);
        release_notes
    } else {
        Vec::new()
    };
    let inventory_notes = job_authority::emit(view, &facts, helper, on_disk, &mut files)
        .map_err(GenerateError::JobAuthority)?;
    let mut notes = advice::expected_notes(&facts);
    notes.extend(facts.private_suggestion);
    notes.extend(release_notes);
    notes.extend(budget_notes);
    notes.extend(velnor_rust::deny_off_note(
        facts.policy,
        &facts.deny_configs,
    ));
    notes.extend(inventory_notes);
    notes.extend(
        excluded
            .iter()
            .map(velnor_rust::ExcludedLockFinding::message),
    );
    Ok((files, notes))
}

pub fn plan_generate(
    view: &RepoView,
    on_disk: &BTreeMap<RepoPath, Vec<u8>>,
    engine_configured: bool,
    out: &mut dyn Write,
) -> Result<(BTreeMap<RepoPath, String>, Vec<Drift>), GenerateError> {
    let (expected, notes) = entry::generated_over(view, on_disk)?;
    for note in notes {
        writeln!(out, "velnor-gen: {note}").ok();
    }
    let external = external::skipped(view, &expected, on_disk)?;
    let drifts = drift(&expected, on_disk, &external);
    Ok((
        expected,
        external::legacy_bypass(drifts, engine_configured, out),
    ))
}

mod zigbuild;
