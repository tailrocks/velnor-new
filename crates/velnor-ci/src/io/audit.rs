// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod build;
mod freshness;
mod groups;
mod inventory;
mod links;
mod lint_reads;
mod options;
mod outside;
mod read_roots;
mod record;
mod selection;
mod setup;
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

pub(super) fn target_triples(facts: &RepoFacts) -> &[String] {
    facts
        .toolchain
        .as_ref()
        .map_or(&[], |toolchain| toolchain.targets.as_slice())
}

fn protected_target_triples(
    facts: &RepoFacts,
    invocations: &[crate::telemetry::Invocation],
    roots: &[&Path],
    view: &velnor_model::RepoView,
) -> Result<Vec<String>, CiError> {
    let mut targets = BTreeSet::new();
    for root in roots {
        targets.extend(super::unit_platforms::target_triples(root)?);
    }
    targets.extend(target_triples(facts).iter().cloned());
    if let Some(target) = build_target_from_env()? {
        targets.insert(target);
    }
    for rust_root in &facts.rust_roots {
        targets.extend(
            velnor_rust::configured_build_targets(view, &rust_root.manifest)
                .map_err(|error| CiError::new(error.to_string()))?,
        );
    }
    for invocation in invocations {
        targets.extend(command_target_triples(&invocation.argv)?);
        if let Some(target) = invocation.execution.get("CARGO_BUILD_TARGET") {
            targets.insert(checked_target(target, "CARGO_BUILD_TARGET")?);
        }
    }
    if targets.remove("host-tuple") {
        for root in roots {
            targets.insert(super::unit_platforms::host_triple(root)?);
        }
    }
    Ok(targets
        .iter()
        .map(|target| target_directory_name(target))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect())
}

fn rustc_roots<'a>(
    workspaces: &'a [super::units::Workspace],
    directory: &'a Path,
) -> Vec<&'a Path> {
    let roots: Vec<&Path> = workspaces
        .iter()
        .map(|workspace| workspace.root.as_path())
        .collect();
    if roots.is_empty() {
        vec![directory]
    } else {
        roots
    }
}

fn target_directory_name(target: &str) -> String {
    let path = Path::new(target);
    match (path.extension(), path.file_stem()) {
        (Some(extension), Some(stem)) if extension == "json" => stem.to_string_lossy().into_owned(),
        _ => target.to_owned(),
    }
}

fn build_target_from_env() -> Result<Option<String>, CiError> {
    let Some(target) = std::env::var_os("CARGO_BUILD_TARGET") else {
        return Ok(None);
    };
    let target = target
        .into_string()
        .map_err(|_| CiError::new("CARGO_BUILD_TARGET is not valid UTF-8"))?;
    Ok(Some(checked_target(&target, "CARGO_BUILD_TARGET")?))
}

fn checked_target(target: &str, source: &str) -> Result<String, CiError> {
    if target.trim().is_empty() {
        return Err(CiError::new(format!("{source} is empty")));
    }
    Ok(target.to_owned())
}

fn command_target_triples(argv: &[String]) -> Result<BTreeSet<String>, CiError> {
    let mut targets = BTreeSet::new();
    let mut words = argv.iter().take_while(|word| word.as_str() != "--");
    while let Some(word) = words.next() {
        if let Some(target) = word.strip_prefix("--target=") {
            targets.insert(checked_target(target, "recorded --target")?);
        } else if word == "--target" {
            let target = words
                .next()
                .ok_or_else(|| CiError::new("recorded --target has no value"))?;
            targets.insert(checked_target(target, "recorded --target")?);
        }
    }
    Ok(targets)
}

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
    compare(&audit.found, &listed, &summary, identified)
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
    let invocations = super::activity::invocations()?;
    let workspaces = workspaces(facts, &checkout.root, directory, None, &inherit)?;
    let target_triples = protected_target_triples(
        facts,
        invocations.as_deref().unwrap_or_default(),
        &rustc_roots(&workspaces, directory),
        &checkout.view,
    )?;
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
    let gathered = setup::gathered_files(
        &facts,
        &workspaces,
        &shared,
        &groups,
        &target_triples,
        &chosen,
    )?;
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
    Err(CiError::new(format!(
        "{INPUTS_LOCK} is stale; run {REBUILD}, then velnor-ci inputs audit --write and commit it\n{}",
        sections.concat().trim_end()
    )))
}
