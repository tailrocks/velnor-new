// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod clock;
mod declarations;
mod failure;
mod generated;
mod invocation;
mod outputs;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::time::SystemTime;

use velnor_model::{RepoFacts, RustRoot};
use velnor_rust::{detect, sha256_hex};

use super::super::units::{Roots, Workspace, apart, outside_tracked};
use super::groups::{
    group_dirs, inheriting, scan_dirs, shared_groups, standalone, stepped, workspaces,
};
use super::inventory::{self, Evidence};
use super::options::max_entries_from_env;
use super::outside::outside_selection;
use super::timing;
use crate::cli::InputsBuildArgs;
use crate::error::CiError;
use invocation::{Invocation, invoked_root, root_directory};
use outputs::{identity, output};

const TARGET_VARIABLE: &str = "CARGO_TARGET_DIR";
const OUT_DIRECTORY_VARIABLE: &str = "MBX_SHARE_OUT_DIR";

struct Builder<'a> {
    directory: &'a Path,
    repository: PathBuf,
    facts: RepoFacts,
    workspaces: Vec<Workspace>,
    directories: Vec<PathBuf>,
    max_entries: usize,
    targets: BTreeSet<PathBuf>,
    roots: BTreeSet<PathBuf>,
    declared: BTreeSet<PathBuf>,
    location: PathBuf,
}

type Identities = BTreeMap<PathBuf, (String, SystemTime)>;

pub(crate) fn build(directory: &Path, args: &InputsBuildArgs) -> Result<String, CiError> {
    let invocation = Invocation::new(&invocation::resolve(&args.command, directory)?);
    let checkout = invocation.checkout(directory)?;
    let facts = detect(&checkout.view).map_err(|e| CiError::new(e.to_string()))?;
    let standalone = standalone(&facts);
    let location = fs::canonicalize(invocation.location(directory))
        .map_err(|e| CiError::new(e.to_string()))?;
    let inherit = inheriting(&facts, &checkout.root, Some(&location))?;
    let step = invocation.step(directory);
    let baseline = invocation.baseline(directory, &step);
    let workspaces = workspaces(
        &facts,
        &checkout.root,
        &step,
        Some((&baseline, &location)),
        &inherit,
    )?;
    apart(&workspaces, &shared_groups(&facts))?;
    outside_tracked(&workspaces, &checkout.root, &checkout.view.tracked_paths)?;
    let directories = scan_dirs(&workspaces);
    invocation.validate_targets(
        directory,
        &workspaces,
        &standalone,
        &inherit,
        &stepped(&facts, &checkout.root, &location, &inherit)?,
        &group_dirs(&facts, &checkout.root),
    )?;
    let mut roots = BTreeSet::from([checkout.root.clone()]);
    roots.extend(args.directory.iter().map(|root| directory.join(root)));
    let mut builder = Builder {
        directory,
        repository: checkout.root,
        facts,
        targets: inventory::exclusions(&workspaces)?,
        workspaces,
        directories,
        max_entries: max_entries_from_env()?,
        roots,
        declared: BTreeSet::new(),
        location,
    };
    let marker = builder.marker_directories();
    match builder.audit(&invocation) {
        Ok(()) => {
            if let Err(error) = failure::clear_failure(&marker) {
                eprintln!("velnor-ci: {error}");
            }
            timing::report();
            Ok(String::new())
        }
        Err(Stop::Refused(error)) => Err(error),
        Err(Stop::Failed(error)) => {
            let failed = failure::Failure::new(invocation.label(), builder.selection(&invocation));
            match failure::record_failure(&marker, &failed) {
                Ok(()) => Err(error),
                Err(record) => Err(CiError::new(format!("{error}; {record}"))),
            }
        }
    }
}

enum Stop {
    Refused(CiError),
    Failed(CiError),
}

impl From<CiError> for Stop {
    fn from(error: CiError) -> Self {
        Self::Failed(error)
    }
}

impl Builder<'_> {
    fn audit(&mut self, invocation: &Invocation) -> Result<(), Stop> {
        if let Some(preflight) = &invocation.preflight {
            self.stabilize(preflight, true, true)?;
        }
        self.stabilize(
            &invocation.command,
            invocation.compiler,
            invocation.cargo && invocation.preflight.is_none(),
        )
    }

    fn invoked(&self) -> Option<&RustRoot> {
        let repository =
            fs::canonicalize(&self.repository).unwrap_or_else(|_| self.repository.clone());
        invoked_root(&self.facts.rust_roots, &repository, &self.location)
    }

    fn selection(&self, invocation: &Invocation) -> Option<invocation::Selection> {
        let root = self.invoked();
        let members = root.map_or(&[][..], |root| root.members.as_slice());
        let canonical =
            fs::canonicalize(&self.repository).unwrap_or_else(|_| self.repository.clone());
        invocation.selection(
            root.map_or("", |root| root.manifest.as_str()),
            members,
            &self.facts.unowned,
            &[&self.repository, &canonical],
        )
    }

    fn marker_directories(&self) -> Vec<PathBuf> {
        self.target_directory().map_or_else(
            || self.directories.clone(),
            |target| vec![target.to_path_buf()],
        )
    }

    fn declared(&self) -> Result<Vec<declarations::Declared>, CiError> {
        declarations::declarations(
            &self.repository,
            &self.facts,
            &self.workspaces,
            &self.location,
            self.invoked()
                .map(|root| root_directory(root, &self.repository))
                .as_deref(),
            self.max_entries,
        )
    }

    fn stabilize(
        &mut self,
        command: &[String],
        replayable: bool,
        invalidate: bool,
    ) -> Result<(), Stop> {
        self.targets.extend(timing::phase("proven", || {
            generated::proven(&self.workspaces, &self.facts.config.nested_target_dirs)
        })?);
        for _ in 0..if replayable { 2 } else { 1 } {
            let declared = timing::phase("declared", || self.declared())?;
            let before = timing::phase("identities", || self.identities())?;
            self.targets.extend(
                declared
                    .iter()
                    .flat_map(|unit| unit.targets.iter().cloned()),
            );
            self.roots.extend(
                declared
                    .iter()
                    .flat_map(|unit| unit.directories.iter().cloned()),
            );
            self.declared
                .extend(declared.iter().flat_map(|unit| unit.paths.iter().cloned()));
            if invalidate {
                let selection = self
                    .selection(&Invocation::new(command))
                    .unwrap_or_default();
                let outside: BTreeSet<&str> = declared
                    .iter()
                    .filter(|unit| !unit.trusted && !selection.selects(&unit.package))
                    .map(|unit| unit.package.as_str())
                    .collect();
                if !outside.is_empty() {
                    return Err(Stop::Refused(outside_selection(
                        &outside,
                        failure::earlier_failure(
                            &self.marker_directories(),
                            self.invoked().map_or("", |root| root.manifest.as_str()),
                            &outside,
                        ),
                    )));
                }
                declarations::invalidate(&declared)?;
            }
            let (entries, complete) = timing::phase("capture", || self.capture())?;
            timing::phase("run", || self.run(command, &entries, complete, &before))?;
            if !replayable
                || timing::phase("declared-after", || self.declared())?
                    .iter()
                    .all(|unit| unit.trusted)
            {
                return Ok(());
            }
        }
        Err(Stop::Failed(CiError::new(
            "build directory declarations did not stabilize after two compiler passes; a compiler pass must leave declared directory membership unchanged before inputs can be audited",
        )))
    }

    fn capture(&self) -> Result<(Evidence, bool), CiError> {
        let mut evidence = Evidence {
            entries: BTreeMap::new(),
            declared: BTreeMap::new(),
            targets: self.targets.clone(),
            foreign_nested_targets: None,
        };
        for path in &self.declared {
            match inventory::state(path) {
                Ok(state) => {
                    evidence.declared.insert(path.clone(), state);
                }
                Err(_) => return Ok((evidence, false)),
            }
        }
        let mut budget = inventory::Budget::new(self.max_entries);
        let roots: BTreeSet<PathBuf> = self
            .roots
            .iter()
            .map(|root| fs::canonicalize(root).unwrap_or_else(|_| root.clone()))
            .collect();
        for root in &roots {
            if !root.exists() {
                continue;
            }
            match inventory::scan(root, &self.targets, &mut budget) {
                Ok(found) => evidence.entries.extend(found.entries),
                Err(error) if budget.overflowed() => {
                    return Err(CiError::new(error.to_string()));
                }
                Err(_) => return Ok((evidence, false)),
            }
        }
        Ok((evidence, true))
    }

    fn identities(&self) -> Result<Identities, CiError> {
        let mut before = BTreeMap::new();
        let roots = Roots::new(&self.workspaces, &self.facts.config.nested_target_dirs);
        for directory in &self.directories {
            for (unit, path) in roots.unit_files(directory)? {
                if output(&unit) {
                    before.insert(path.clone(), identity(&path)?);
                }
            }
        }
        Ok(before)
    }

    fn target_directory(&self) -> Option<&Path> {
        self.workspaces
            .iter()
            .filter_map(|workspace| {
                let root = fs::canonicalize(&workspace.root).ok()?;
                self.location
                    .starts_with(&root)
                    .then_some((root.components().count(), workspace))
            })
            .max_by_key(|(depth, _)| *depth)
            .map(|(_, workspace)| workspace.target_directory.as_path())
    }

    fn run(
        &self,
        command: &[String],
        entries: &Evidence,
        complete: bool,
        before: &Identities,
    ) -> Result<(), CiError> {
        let started = self
            .directories
            .iter()
            .map(|directory| clock::Clock::new(directory))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| {
                CiError::new(format!("cannot establish build filesystem clock: {error}"))
            })?;
        let mut build = Command::new(&command[0]);
        build.args(&command[1..]).current_dir(self.directory);
        super::super::mbx_reports::assign(&mut build, command);
        crate::cargo_run::leave_cargo_run(&mut build);
        if Invocation::new(command).cargo {
            build.env(OUT_DIRECTORY_VARIABLE, "0");
            if std::env::var_os(TARGET_VARIABLE).is_none()
                && let Some(target) = self.target_directory()
            {
                build.env(TARGET_VARIABLE, target);
            }
        }
        let status = build
            .status()
            .map_err(|e| CiError::new(format!("cannot run build command: {e}")))?;
        self.record(
            entries,
            complete,
            before,
            &started,
            status,
            Invocation::new(command).compiler,
        )?;
        if !status.success() {
            return Err(CiError::new(format!("build command failed: {status}")));
        }
        Ok(())
    }

    fn record(
        &self,
        entries: &Evidence,
        complete: bool,
        before: &Identities,
        started: &[clock::Clock],
        status: ExitStatus,
        compiler: bool,
    ) -> Result<(), CiError> {
        let mut evidence = entries.clone();
        if compiler && status.success() {
            evidence
                .targets
                .extend(generated::targets(
                    &self.workspaces,
                    &self.facts.config.nested_target_dirs,
                    entries,
                    before,
                )?);
        }
        let roots = Roots::new(&self.workspaces, &self.facts.config.nested_target_dirs);
        let scan = |directory: &PathBuf| roots.scan(directory, status.success());
        let scanned = self.directories.iter().map(scan).collect::<Result<Vec<_>, _>>()?;
        evidence.foreign_nested_targets = inventory::foreign_nested_targets(&scanned);
        let bytes = serde_json::to_vec(&evidence).map_err(|e| CiError::new(e.to_string()))?;
        let digest = sha256_hex(&bytes);
        for ((directory, started), units) in self.directories.iter().zip(started).zip(scanned) {
            let store = directory.join(inventory::STORE);
            let saved = store.join(format!("{digest}.json"));
            if complete && status.success() {
                fs::create_dir_all(&store)
                    .and_then(|()| fs::write(&saved, &bytes))
                    .map_err(|e| CiError::new(format!("cannot save input inventory: {e}")))?;
            }
            for (unit, file) in units {
                if !output(&unit) {
                    continue;
                }
                let current = identity(&file)?;
                let previous = before.get(&file);
                if previous == Some(&current) {
                    continue;
                }
                let receipt = inventory::receipt_path(&file);
                let newer = current.1 > started.modified
                    || previous.is_some() && current.1 == started.modified;
                if complete && status.success() && newer {
                    let record = inventory::receipt(&file, saved.clone(), digest.clone())
                        .map_err(|e| CiError::new(e.to_string()))?;
                    let text =
                        serde_json::to_vec(&record).map_err(|e| CiError::new(e.to_string()))?;
                    fs::write(&receipt, text).map_err(|e| {
                        CiError::new(format!("cannot save {}: {e}", receipt.display()))
                    })?;
                } else if receipt.exists() {
                    fs::remove_file(&receipt).map_err(|e| {
                        CiError::new(format!("cannot invalidate {}: {e}", receipt.display()))
                    })?;
                }
            }
        }
        Ok(())
    }
}
