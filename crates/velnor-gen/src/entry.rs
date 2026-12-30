// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::io::Write;

use velnor_model::{RepoPath, RepoView};
use velnor_rust::{METADATA_PATH, metadata_file};

use crate::{Drift, GenerateError};

pub fn expected_with_notes(
    view: &RepoView,
) -> Result<(BTreeMap<RepoPath, String>, Vec<String>), GenerateError> {
    expected_over(view, &BTreeMap::new())
}

#[derive(Debug, Default)]
pub struct Generated {
    pub files: BTreeMap<RepoPath, String>,
    pub notes: Vec<String>,
    pub trusted: BTreeMap<RepoPath, String>,
}

pub fn expected_traced(view: &RepoView) -> Result<Generated, GenerateError> {
    traced_over(view, &BTreeMap::new())
}

pub fn expected_over(
    view: &RepoView,
    on_disk: &BTreeMap<RepoPath, Vec<u8>>,
) -> Result<(BTreeMap<RepoPath, String>, Vec<String>), GenerateError> {
    traced_over(view, on_disk).map(|generated| (generated.files, generated.notes))
}

fn traced_over(
    view: &RepoView,
    on_disk: &BTreeMap<RepoPath, Vec<u8>>,
) -> Result<Generated, GenerateError> {
    let facts = velnor_rust::detect(view)?;
    let syntax = facts.config.lint_syntax();
    let excluded = velnor_rust::excluded_lock_findings(view)?;
    if let Some(finding) = excluded.iter().find(|finding| finding.refusal) {
        return Err(GenerateError::ExcludedLockRun(finding.clone()));
    }
    let helper = crate::helper_gate::pinned_helper(view, &facts)?;
    crate::helper_gate::check_stack_tools(view, &facts)?;
    if let Some(roots) = velnor_rust::source_roots_over_limit(&facts) {
        return Err(GenerateError::TooManySourceRoots(roots));
    }
    if facts.config.self_hosted_pools().is_some() {
        crate::self_hosted::require_no_written_label(
            facts
                .config
                .runner_keys()
                .map(|(key, label)| (key, label.as_str())),
        )?;
    }
    let mise = crate::mise_version::read(view)?;
    crate::mise_version::check_lock(view, mise)?;
    let (mut plan, mut files, budget_notes) =
        crate::plan_render::plan_and_render(view, &facts, mise)?;
    let listed = crate::plan_render::routed(view, &facts, &mut plan, &mut files, mise)?;
    let mut trusted = BTreeMap::new();
    if files.contains_key(&velnor_model::WORKFLOW_PATH) {
        trusted.insert(
            velnor_model::WORKFLOW_PATH,
            velnor_render::trusted_workflow_steps(&plan, mise, syntax)
                .map_err(GenerateError::Rules)?,
        );
    }
    let release_notes = if let Some(helper) = helper {
        let cleanup_runner = crate::plan_render::cleanup_runner(
            &plan,
            helper,
            &facts.config.runner,
            facts.config.cleanup_runner.as_ref(),
        )?;
        let reusable = crate::reusable::reusable_workflows(
            view,
            helper,
            &plan,
            &facts.config,
            cleanup_runner.as_ref(),
            &listed,
        )?;
        files.extend(reusable);
        if let Some(runner) = &cleanup_runner
            && let Some(cleanup) = velnor_render::delta_cleanup(helper, &plan.name, runner, syntax)
        {
            files.insert(velnor_render::DELTA_CLEANUP_PATH, cleanup);
        }
        let release = crate::release::release_workflow(view, &facts, helper, &files, mise)?;
        files.extend(release.files);
        trusted.extend(release.trusted);
        files.extend(crate::homebrew::homebrew_workflow(
            view, helper, &files, on_disk, mise, syntax,
        )?);
        let image = crate::image::image_workflow(view, &facts, helper, &files, mise)?;
        files.extend(image.files);
        trusted.extend(image.trusted);
        release.notes
    } else {
        Vec::new()
    };
    let inventory_notes = crate::job_authority::emit(view, &facts, helper, on_disk, &mut files)
        .map_err(GenerateError::JobAuthority)?;
    if facts.config.self_hosted_pools().is_some() {
        crate::self_hosted::require_no_hosted_runner(&files)?;
    }
    if let Some(helper) = helper.filter(|helper| {
        helper
            .version()
            .at_least(velnor_model::helper_gates::SOURCES_QUEUE_HELPER)
    }) {
        let labels = crate::reusable::self_hosted_labels(view, helper, &facts.config)?;
        crate::self_hosted::require_own_producer_pool(&files, &facts.config, &labels)?;
    }
    let mut notes = crate::advice::expected_notes(&facts);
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
    Ok(Generated {
        files,
        notes,
        trusted,
    })
}

pub fn plan_generate(
    view: &RepoView,
    on_disk: &BTreeMap<RepoPath, Vec<u8>>,
    engine_configured: bool,
    out: &mut dyn Write,
) -> Result<(BTreeMap<RepoPath, String>, Vec<Drift>), GenerateError> {
    let (expected, notes) = generated_over(view, on_disk)?;
    for note in notes {
        writeln!(out, "velnor-gen: {note}").ok();
    }
    let external = crate::external::skipped(view, &expected, on_disk)?;
    let drifts = crate::drift(&expected, on_disk, &external);
    Ok((
        expected,
        crate::external::legacy_bypass(drifts, engine_configured, out),
    ))
}

pub fn generated_files(view: &RepoView) -> Result<BTreeMap<RepoPath, String>, GenerateError> {
    generated_with_notes(view).map(|(files, _)| files)
}

pub fn generated_with_notes(
    view: &RepoView,
) -> Result<(BTreeMap<RepoPath, String>, Vec<String>), GenerateError> {
    generated_over(view, &BTreeMap::new())
}

pub(crate) fn generated_over(
    view: &RepoView,
    on_disk: &BTreeMap<RepoPath, Vec<u8>>,
) -> Result<(BTreeMap<RepoPath, String>, Vec<String>), GenerateError> {
    let (mut files, notes) = expected_over(view, on_disk)?;
    files.insert(
        METADATA_PATH,
        metadata_file(view).map_err(GenerateError::Metadata)?,
    );
    Ok((files, notes))
}

pub fn expected_files(view: &RepoView) -> Result<BTreeMap<RepoPath, String>, GenerateError> {
    expected_with_notes(view).map(|(files, _)| files)
}

#[must_use]
pub fn build_commit() -> &'static str {
    option_env!("VELNOR_COMMIT").unwrap_or("unknown")
}
