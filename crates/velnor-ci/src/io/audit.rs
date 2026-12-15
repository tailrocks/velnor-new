// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod bounded;
mod build;
mod freshness;
mod groups;
mod inventory;
mod links;
mod lint_reads;
mod nested_project;
mod options;
mod outside;
mod read_roots;
mod record;
mod selection;
mod setup;
mod test_runs;
mod timing;
mod tracked;
mod unhashed;

pub(crate) use build::build;
pub use lint_reads::MAX_LINT_READS_BYTES;
pub use lint_reads::export_lint_reads;
pub use options::AuditOptions;
pub(crate) use options::max_entries_from_env;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use velnor_gen::io::{Checkout, read_checkout};
use velnor_model::{CompileInputs, MemberDependency, RepoFacts, RepoPath};
use velnor_rust::{
    INPUTS_IDENTITY_HELPER, INPUTS_LOCK, Owners, detect, inputs_lock_text, parse_inputs_lock,
    unlisted,
};

use super::unit_platforms::platforms;
use super::units::{apart, outside_tracked};
use crate::cli::{AuditArgs, InputsReadsExportArgs};
use crate::coverage::{Built, Fingerprint};
use crate::error::CiError;
use crate::platform::Platforms;
use groups::{audit_inheriting, group_dirs, shared_groups, workspaces};
use record::modified;
use selection::{selected, within};

const REBUILD: &str = "velnor-ci inputs build -- cargo clippy --workspace --all-targets, then velnor-ci inputs build -- cargo build --workspace --all-targets";

mod dep_info;

pub(super) use dep_info::{Restored, UnitIdentity};

pub(super) struct Audit<'a> {
    repository: &'a Path,
    owners: Owners<'a>,
    tracked: &'a BTreeSet<RepoPath>,
    freshness: freshness::Freshness,
    diagnostic: freshness::Freshness,
    pub(super) fingerprints: BTreeMap<(usize, String, String), (String, Fingerprint)>,
    pub(super) foreign: BTreeMap<(usize, String, String), (String, Fingerprint)>,
    pub(super) unhashed: Vec<unhashed::Pending>,
    pub(super) runs: BTreeMap<(usize, String, String), String>,
    pub(super) placed: BTreeSet<(usize, String)>,
    pub(super) rooted: BTreeSet<(usize, String)>,
    pub(super) present: BTreeSet<(usize, String, String)>,
    pub(super) foreign_nested_targets: BTreeSet<PathBuf>,
    pub(super) nested_credited: BTreeSet<usize>,
    pub(super) scripts: BTreeMap<(usize, String), BTreeMap<RepoPath, SystemTime>>,
    outputs: dep_info::BuildOutputs,
    targets: Vec<RepoPath>,
    roots: Vec<PathBuf>,
    workspace_manifests: Vec<RepoPath>,
    members: BTreeMap<String, Vec<usize>>,
    found: CompileInputs,
    /// Bytes read from each Cargo root's target directory, bounded per root.
    target_bytes: Vec<u64>,
    restored: Vec<BTreeMap<String, BTreeSet<String>>>,
    executed: Option<BTreeSet<String>>,
    excused: BTreeSet<(usize, String)>,
    stale: Vec<String>,
    units: usize,
    pub(super) built: Vec<Built>,
}

pub fn audit_inputs(directory: &Path, options: &AuditOptions) -> Result<String, CiError> {
    audit_inputs_with_lint_reads(directory, options, None)
}

pub fn audit_inputs_with_lint_reads(
    directory: &Path,
    options: &AuditOptions,
    lint_reads: Option<&Path>,
) -> Result<String, CiError> {
    let manifest = lint_reads
        .map(|path| self::lint_reads::load(path, options.root.as_deref()))
        .transpose()?;
    let mut checkout = read_checkout(directory).map_err(|error| failed(&error))?;
    let mut listed = checkout
        .view
        .files
        .remove(&INPUTS_LOCK)
        .map(|bytes| parse_inputs_lock(&bytes))
        .transpose()
        .map_err(|error| failed(&error))?
        .unwrap_or_default();
    let facts = detect(&checkout.view).map_err(|error| failed(&error))?;
    let (mut audit, chosen) = observe_inputs(&checkout, &facts, directory, options, true)?;
    if let Some(manifest) = manifest {
        for (path, owners) in manifest {
            audit.found.entry(path).or_default().extend(owners);
        }
    }
    let identified = facts
        .helper
        .as_ref()
        .is_some_and(|helper| helper.version().at_least(INPUTS_IDENTITY_HELPER));
    let reads: usize = audit.found.values().map(BTreeSet::len).sum();
    let summary = report_summary(reads, audit.units, &audit.foreign_nested_targets);
    if options.write {
        let lock = checkout.root.join(INPUTS_LOCK.as_str());
        write_lock(&lock, &audit.found, identified)?;
        return Ok(format!("wrote {INPUTS_LOCK}: {summary}\n"));
    }
    if options.root.is_some() {
        listed = within(listed, &facts, &chosen);
    }
    let nested = &facts.config.nested_target_dirs;
    compare(&audit.found, &listed, &summary, identified, nested)
}

pub(super) fn run_audit(directory: &Path, args: AuditArgs) -> Result<String, CiError> {
    let options = AuditOptions {
        write: args.write,
        root: args.root,
        max_directory_entries: max_entries_from_env()?,
        ..AuditOptions::default()
    };
    audit_inputs_with_lint_reads(directory, &options, args.lint_reads.as_deref())
}

pub(super) fn run_export(
    directory: &Path,
    args: &InputsReadsExportArgs,
) -> Result<String, CiError> {
    lint_reads::export_lint_reads(directory, &args.root, &args.out, max_entries_from_env()?)
}

fn observe_inputs<'a>(
    checkout: &'a Checkout,
    facts: &'a RepoFacts,
    directory: &Path,
    options: &AuditOptions,
    complete: bool,
) -> Result<(Audit<'a>, Vec<bool>), CiError> {
    let inherit = audit_inheriting(facts, &checkout.root, directory, options)?;
    let workspaces = workspaces(facts, &checkout.root, directory, None, &inherit)?;
    let shared = shared_groups(facts);
    apart(&workspaces, &shared)?;
    outside_tracked(&workspaces, &checkout.root, &checkout.view.tracked_paths)?;
    let chosen = selected(facts, &shared, options.root.as_deref())?;
    let groups = group_dirs(facts, &checkout.root);
    let mut audit = setup::begin(
        checkout,
        facts,
        &workspaces,
        &groups,
        options.max_directory_entries,
    )?;
    audit.restored = setup::restored_hashes(
        &workspaces,
        &shared,
        &groups,
        super::restored_units::head(directory).as_deref(),
    )?;
    audit.executed = test_runs::executed_runs()?;
    let mut gathered = setup::gathered_files(
        facts,
        &workspaces,
        &shared,
        &groups,
        &test_runs::target_directories()?,
        &chosen,
    )?;
    audit.retain_executed_runs(&mut gathered);
    audit.note_build_outputs(&gathered)?;
    for (unit, file, indices) in gathered {
        audit.record(&indices, &file, unit)?;
    }
    audit.record_unhashed()?;
    audit.orphans();
    if complete {
        verify_complete(facts, &workspaces, &shared, &groups, &chosen, &audit)?;
    }
    audit.check_stale()?;
    Ok((audit, chosen))
}

fn verify_complete(
    facts: &RepoFacts,
    workspaces: &[crate::io::units::Workspace],
    shared: &[Vec<usize>],
    groups: &[PathBuf],
    chosen: &[bool],
    audit: &Audit<'_>,
) -> Result<(), CiError> {
    let gated = gated(facts);
    let platforms = workspaces
        .iter()
        .zip(&audit.built)
        .map(|(workspace, built)| {
            if gated {
                platforms(&workspace.root, built)
            } else {
                Ok(Platforms::default())
            }
        })
        .collect::<Result<Vec<_>, _>>()?;
    let effective: Vec<PathBuf> = (0..workspaces.len())
        .map(|index| {
            shared
                .iter()
                .zip(groups)
                .find(|(indices, _)| indices.contains(&index))
                .map_or_else(
                    || workspaces[index].build_directory.clone(),
                    |(_, directory)| {
                        if workspaces[index].shares_build_directory() {
                            directory.clone()
                        } else {
                            workspaces[index].build_directory.clone()
                        }
                    },
                )
        })
        .collect();
    setup::complete(facts, chosen, &effective, &audit.built, &platforms)
}

fn failed(error: &dyn std::fmt::Display) -> CiError {
    CiError::new(error.to_string())
}

fn report_summary(reads: usize, units: usize, foreign_targets: &BTreeSet<PathBuf>) -> String {
    let summary = format!("{reads} reads from {units} unit files");
    if foreign_targets.is_empty() {
        return summary;
    }
    format!(
        "{summary}\nforeign nested Cargo target roots: {}",
        foreign_targets
            .iter()
            .map(|path| path.display().to_string())
            .collect::<Vec<_>>()
            .join(", ")
    )
}

fn gated(facts: &RepoFacts) -> bool {
    let platformed = |dependencies: &[MemberDependency]| {
        dependencies
            .iter()
            .any(|dependency| dependency.platform.is_some())
    };
    facts
        .rust_roots
        .iter()
        .flat_map(|root| &root.members)
        .any(|member| platformed(&member.dependencies))
        || facts
            .unowned
            .values()
            .any(|package| platformed(&package.dependencies))
}

fn write_lock(lock: &Path, found: &CompileInputs, identified: bool) -> Result<(), CiError> {
    if let Some(parent) = lock.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| CiError::new(format!("cannot create {}: {e}", parent.display())))?;
    }
    fs::write(lock, inputs_lock_text(found, identified))
        .map_err(|e| CiError::new(format!("cannot write {}: {e}", lock.display())))
}

fn compare(
    found: &CompileInputs,
    listed: &CompileInputs,
    summary: &str,
    identified: bool,
    nested_target_dirs: &[RepoPath],
) -> Result<String, CiError> {
    let missing = unlisted(found, listed);
    let unread = unlisted(listed, found);
    if missing.is_empty() && unread.is_empty() {
        return Ok(format!("{INPUTS_LOCK} lists every read: {summary}\n"));
    }
    let sections: Vec<String> = [
        ("reads it does not list", missing),
        ("lines nothing reads", unread),
    ]
    .into_iter()
    .filter(|(_, entries)| !entries.is_empty())
    .map(|(heading, entries)| format!("{heading}:\n{}", inputs_lock_text(&entries, identified)))
    .collect();
    let local = if nested_target_dirs.is_empty() {
        ""
    } else {
        " (nested_target_dirs is declared: set RUNNER_TEMP to an empty directory for every one of these commands, and run the tests with velnor-ci inputs build -- cargo nextest run before the audit)"
    };
    Err(CiError::new(format!(
        "{INPUTS_LOCK} is stale; run {REBUILD}, then velnor-ci inputs audit --write and commit it{local}\n{}",
        sections.concat().trim_end()
    )))
}
