// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use velnor_model::RepoPath;
use velnor_rust::{Located, Owner, add_reads, locate, rerun_if_changed};

use super::super::units::UnitFile;
use super::freshness::Cause;
use super::unhashed::Pending;
use super::{Audit, REBUILD, Restored, UnitIdentity};
use crate::coverage::{Fingerprint, MoreInputs, RunGap, Unit, UnitKind};
use crate::error::CiError;

impl Audit<'_> {
    pub(super) fn check_stale(&self) -> Result<(), CiError> {
        if self.stale.is_empty() {
            return Ok(());
        }
        Err(CiError::new(format!(
            "found stale dep-info {}; rebuild every observed target through {REBUILD} or delete its stale unit files before auditing inputs",
            self.stale.join(", ")
        )))
    }

    pub(super) fn record(
        &mut self,
        indices: &[usize],
        file: &Path,
        unit: UnitFile,
    ) -> Result<(), CiError> {
        match unit {
            UnitFile::Fingerprint {
                configuration,
                package,
                hash,
                name,
            } => {
                let owners = self.member_owners(&package, indices);
                for index in indices.iter().filter(|index| !owners.contains(index)) {
                    if let Some(fingerprint) = Fingerprint::parse(&name) {
                        self.foreign.insert(
                            (*index, configuration.clone(), hash.clone()),
                            (package.clone(), fingerprint),
                        );
                    }
                }
                for index in owners {
                    self.fingerprint(
                        index,
                        configuration.clone(),
                        package.clone(),
                        hash.clone(),
                        &name,
                    );
                }
            }
            UnitFile::DepInfo {
                configuration,
                hash: Some(hash),
                ..
            } => self.record_dep_info(indices, file, &configuration, &hash)?,
            UnitFile::DepInfo {
                configuration,
                hash: None,
                stem,
            } => self.unhashed.push(Pending {
                indices: indices.to_vec(),
                file: file.to_path_buf(),
                configuration,
                stem,
            }),
            UnitFile::Script {
                profile,
                package,
                hash,
            } => {
                let owners = self.member_owners(&package, indices);
                if let Some(first) = owners.first() {
                    let base = self.roots[*first].clone();
                    self.script(&base, &owners, file, &profile, &package, &hash)?;
                }
            }
            UnitFile::BuildOutput {
                configuration,
                package,
                hash,
            } => {
                let owners = self.member_owners(&package, indices);
                if !owners.is_empty() {
                    let target = indices[0];
                    self.build_output(&owners, target, file, &configuration, &package, &hash)?;
                }
            }
            UnitFile::Directory { name, root } => {
                for index in indices {
                    self.directory(*index, name.clone(), root);
                }
            }
            UnitFile::ForeignTargetRoot(root) => {
                let label = root.label();
                let path = Path::new(&label)
                    .strip_prefix(self.repository)
                    .unwrap_or_else(|_| Path::new(&label))
                    .to_path_buf();
                self.foreign_nested_targets.insert(path.clone());
                for index in indices {
                    self.credit_nested_project(*index, &path)?;
                }
            }
            UnitFile::NestedDepInfo { declared } => {
                self.refuse_nested_reads(indices[0], &declared, file)?;
            }
        }
        Ok(())
    }

    pub(super) fn record_dep_info(
        &mut self,
        indices: &[usize],
        file: &Path,
        configuration: &str,
        hash: &str,
    ) -> Result<(), CiError> {
        let mut hits: Vec<(usize, (String, Fingerprint))> = Vec::new();
        for index in indices {
            let key = (*index, configuration.to_owned(), hash.to_owned());
            self.present.insert(key.clone());
            if let Some(identity) = self.fingerprints.get(&key) {
                hits.push((*index, identity.clone()));
            }
        }
        let found = match hits.first() {
            Some((_, (package, _))) => Some(package.clone()),
            None => indices.iter().find_map(|index| {
                self.foreign
                    .get(&(*index, configuration.to_owned(), hash.to_owned()))
                    .map(|(package, _)| package.clone())
            }),
        };
        let Some(package) = found else {
            let unit = file.parent().and_then(Path::parent);
            if unit.is_some_and(|unit| {
                crate::io::delta_freshness::invalidated_unit(unit, configuration)
            }) {
                return Ok(());
            }
            return Err(CiError::new(format!(
                "{} belongs to a unit with no fingerprint, so no build-script run can be matched to it; rebuild every observed target in this checkout through {REBUILD}",
                file.display()
            )));
        };
        let budget = hits.first().map_or(indices[0], |(index, _)| *index);
        let base = self.roots[budget].clone();
        let Some((source, _)) = self.dep_info(
            &base,
            budget,
            file,
            &package,
            Restored { indices, hash },
            UnitIdentity::Fingerprint {
                target: indices[0],
                configuration,
                hash,
            },
        )?
        else {
            return Ok(());
        };
        for (index, (package, fingerprint)) in hits {
            self.built[index].units.insert(Unit {
                configuration: configuration.to_owned(),
                kind: fingerprint.kind,
                package,
                target: fingerprint.target,
                source: source.clone(),
            });
        }
        Ok(())
    }

    pub(in crate::io) fn excused(&self, restored: Restored<'_>, dep_info: &str) -> bool {
        let digest = crate::restored_units::digest(dep_info);
        restored
            .indices
            .iter()
            .filter_map(|index| self.restored[*index].get(restored.hash))
            .any(|digests| digests.contains(&digest))
    }

    pub(super) fn retain_executed_runs(&self, gathered: &mut Vec<(UnitFile, PathBuf, Vec<usize>)>) {
        let Some(executed) = &self.executed else {
            return;
        };
        gathered.retain(|(unit, _, _)| match unit {
            UnitFile::Fingerprint { hash, name, .. } => {
                !name.starts_with("run-") || executed.contains(hash)
            }
            UnitFile::BuildOutput { hash, .. } => executed.contains(hash),
            _ => true,
        });
    }

    pub(super) fn member_owners(&self, package: &str, indices: &[usize]) -> Vec<usize> {
        match self.members.get(package) {
            Some(owners) => indices
                .iter()
                .copied()
                .filter(|index| owners.contains(index))
                .collect(),
            None => indices.to_vec(),
        }
    }

    fn build_output(
        &mut self,
        indices: &[usize],
        target: usize,
        file: &Path,
        configuration: &str,
        package: &str,
        hash: &str,
    ) -> Result<(), CiError> {
        let script = self.outputs.script_of(target, configuration, hash);
        let text = self.build_output_text(indices[0], file)?;
        let built = modified(file)?;
        let paths = rerun_if_changed(&text);
        let mut seen = BTreeSet::new();
        for &index in indices {
            let known: Vec<(RepoPath, SystemTime)> = script
                .as_ref()
                .and_then(|script| self.scripts.get(&(index, script.clone())))
                .into_iter()
                .flatten()
                .map(|(source, compiled)| (source.clone(), *compiled))
                .collect();
            let scripts: Vec<RepoPath> = known
                .iter()
                .filter(|(_, compiled)| *compiled <= built)
                .map(|(source, _)| source.clone())
                .collect();
            if known.is_empty()
                && script
                    .as_ref()
                    .is_some_and(|script| self.excused.contains(&(index, script.clone())))
            {
                self.present
                    .insert((index, configuration.to_owned(), hash.to_owned()));
                continue;
            }
            let mut gap = if known.is_empty() {
                Some(RunGap::Uncompiled)
            } else {
                scripts.is_empty().then_some(RunGap::Older)
            };
            let mut current = false;
            for source in scripts {
                let mut ran = false;
                for owner in self.owners.of(Some(package), &source) {
                    let base = owner.directory().map_or_else(
                        || self.repository.to_path_buf(),
                        |d| self.repository.join(d.as_str()),
                    );
                    if let Some((first, cause)) = self
                        .changed_inputs(&base, &paths, built, file, true, 1)?
                        .into_iter()
                        .next()
                    {
                        if gap.is_none() {
                            gap = Some(self.stale_gap(&base, &paths, built, file, first, cause));
                        }
                        continue;
                    }
                    ran = true;
                    if seen.insert((owner.manifest().clone(), owner.directory().cloned())) {
                        self.credit(&owner, &base, &paths, true);
                        self.units += 1;
                    }
                }
                if ran {
                    current = true;
                    self.built[index].units.insert(Unit {
                        configuration: configuration.to_owned(),
                        kind: UnitKind::Run,
                        package: package.to_owned(),
                        target: String::new(),
                        source,
                    });
                }
            }
            if current {
                self.present
                    .insert((index, configuration.to_owned(), hash.to_owned()));
            } else if let Some(gap) = gap {
                self.built[index].run_gaps.insert(
                    (
                        configuration.to_owned(),
                        package.to_owned(),
                        hash.to_owned(),
                    ),
                    gap,
                );
            }
        }
        Ok(())
    }

    fn stale_gap(
        &mut self,
        base: &Path,
        paths: &[String],
        built: SystemTime,
        output: &Path,
        first: String,
        cause: Cause,
    ) -> RunGap {
        std::mem::swap(&mut self.freshness, &mut self.diagnostic);
        let all = self.changed_inputs(base, paths, built, output, true, usize::MAX);
        std::mem::swap(&mut self.freshness, &mut self.diagnostic);
        let more = all.map_or(MoreInputs::default(), |all| {
            all.iter()
                .skip(1)
                .fold(MoreInputs::default(), |mut more, (_, cause)| {
                    match cause {
                        Cause::Changed => more.changed += 1,
                        Cause::Unproven => more.unproven += 1,
                    }
                    more
                })
        });
        match cause {
            Cause::Changed => RunGap::Stale { input: first, more },
            Cause::Unproven => RunGap::Unproven { input: first, more },
        }
    }

    pub(super) fn credit_everything(&mut self, owner: &Owner<'_>) {
        add_reads(
            &mut self.found,
            self.tracked,
            owner,
            &[None],
            false,
            &self.targets,
        );
    }

    pub(super) fn credit(
        &mut self,
        owner: &Owner<'_>,
        base: &Path,
        paths: &[String],
        declared: bool,
    ) {
        let mut reads = Vec::new();
        for path in paths {
            match locate(self.repository, base, path) {
                Located::Inside(read) => reads.push(Some(read)),
                Located::Repository => reads.push(None),
                Located::Outside => {}
            }
            if let Ok(Located::Inside(target)) =
                fs::canonicalize(base.join(path)).map(|target| locate(self.repository, &target, ""))
            {
                reads.push(Some(target));
            }
        }
        add_reads(
            &mut self.found,
            self.tracked,
            owner,
            &reads,
            declared,
            &self.targets,
        );
    }
}

pub(super) fn modified(path: &Path) -> Result<SystemTime, CiError> {
    fs::metadata(path)
        .and_then(|metadata| metadata.modified())
        .map_err(|e| CiError::new(format!("cannot read mtime of {}: {e}", path.display())))
}
