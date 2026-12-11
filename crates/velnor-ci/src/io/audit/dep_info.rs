// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use velnor_model::RepoPath;
use velnor_rust::{Located, dep_info_paths, locate, normalize, rerun_if_changed, resolve};

use super::super::units::UnitFile;
use super::bounded::read;
use super::inventory::unresolved;
use super::links::{self, Links, Resolved};
use super::tracked;
use super::{Audit, modified};
use crate::error::CiError;
use crate::io::{SOURCE_LIMIT, SOURCE_TOTAL_LIMIT};

mod unexplained;

const ROOT_OUTPUT_LIMIT: u64 = 8 << 10;
const FINGERPRINT_LIMIT: u64 = 1 << 20;

#[derive(Clone, Copy)]
pub(in crate::io) enum UnitIdentity<'a> {
    Fingerprint {
        target: usize,
        configuration: &'a str,
        hash: &'a str,
    },
    BuildScript,
}

#[derive(Clone, Copy)]
pub(in crate::io) struct Restored<'a> {
    pub(in crate::io) indices: &'a [usize],
    pub(in crate::io) hash: &'a str,
}

struct Run {
    out: Option<PathBuf>,
    undeclared: bool,
}

#[derive(Default)]
pub(super) struct BuildOutputs {
    runs: BTreeMap<(usize, String, String), Run>,
    texts: BTreeMap<PathBuf, String>,
    linked: Resolved,
    read_only: BTreeMap<usize, Vec<PathBuf>>,
}

impl Audit<'_> {
    pub(in crate::io) fn dep_info(
        &mut self,
        workspace: &Path,
        index: usize,
        file: &Path,
        package: &str,
        restored: Restored<'_>,
        unit: UnitIdentity<'_>,
    ) -> Result<Option<(RepoPath, SystemTime)>, CiError> {
        let text = read(
            file,
            &mut self.target_bytes[index],
            SOURCE_LIMIT,
            "dep-info file",
        )?;
        let built = modified(file)?;
        let paths = dep_info_paths(&text);
        let excused = self.excused(restored, &text);
        let Some(source) = self.unit_source(workspace, &paths, Some(package)) else {
            return Ok(None);
        };
        if !self
            .changed_inputs(workspace, &paths, built, file, false, 1)?
            .is_empty()
        {
            if excused {
                self.excused.extend(
                    restored
                        .indices
                        .iter()
                        .map(|i| (*i, restored.hash.to_owned())),
                );
            } else if !self.owners.of(Some(package), &source).is_empty() {
                self.stale.push(file.display().to_string());
            }
            return Ok(None);
        }
        let own = self.run_of(unit).and_then(|run| run.out.clone());
        self.refuse_unexplained_reads(workspace, index, own.as_deref(), file, &paths)?;
        if self.run_of(unit).is_some() {
            let inside: Vec<RepoPath> = paths
                .iter()
                .filter_map(|path| match locate(self.repository, workspace, path) {
                    Located::Inside(source) if self.tracked.contains(&source) => Some(source),
                    _ => None,
                })
                .collect();
            tracked::refuse_replaced(self.repository, file, &inside)?;
        }
        let unseen = self.reads_unseen_output(workspace, unit, &paths)?;
        for owner in self.owners.of(Some(package), &source) {
            self.credit(&owner, workspace, &paths, false);
            if unseen {
                self.credit_everything(&owner);
            }
        }
        self.units += 1;
        Ok(Some((source, built)))
    }
}

impl BuildOutputs {
    pub(super) fn script_of(
        &self,
        target: usize,
        configuration: &str,
        run: &str,
    ) -> Option<String> {
        self.linked
            .scripts
            .get(&(target, configuration.to_owned(), run.to_owned()))
            .cloned()
    }
}

impl Audit<'_> {
    pub(in crate::io) fn note_build_outputs(
        &mut self,
        files: &[(UnitFile, PathBuf, Vec<usize>)],
    ) -> Result<(), CiError> {
        let mut links = Links::default();
        for (unit, output, indices) in files {
            let Some(&budget) = indices.first() else {
                continue;
            };
            match unit {
                UnitFile::BuildOutput {
                    configuration,
                    hash,
                    ..
                } => {
                    self.note_run(output, budget, configuration, hash)?;
                }
                UnitFile::Fingerprint {
                    configuration,
                    hash,
                    name,
                    ..
                } => {
                    if let Some(kind) = links::kind(name) {
                        let text = read(
                            output,
                            &mut self.target_bytes[budget],
                            FINGERPRINT_LIMIT,
                            "fingerprint file",
                        )?;
                        links.note(kind, output, &text, budget, configuration, hash)?;
                    }
                }
                _ => {}
            }
        }
        self.outputs.linked = links.resolve()?;
        Ok(())
    }

    fn note_run(
        &mut self,
        output: &Path,
        budget: usize,
        configuration: &str,
        hash: &str,
    ) -> Result<(), CiError> {
        let text = read(
            output,
            &mut self.target_bytes[budget],
            SOURCE_TOTAL_LIMIT,
            "build-script output",
        )?;
        let out = self.recorded_root(output, budget)?;
        self.outputs.runs.insert(
            (budget, configuration.to_owned(), hash.to_owned()),
            Run {
                out,
                undeclared: rerun_if_changed(&text).is_empty(),
            },
        );
        self.outputs.texts.insert(output.to_path_buf(), text);
        Ok(())
    }

    fn recorded_root(&mut self, output: &Path, index: usize) -> Result<Option<PathBuf>, CiError> {
        let Some(file) = output
            .parent()
            .map(|directory| directory.join("root-output"))
            .filter(|file| file.is_file())
        else {
            return Ok(None);
        };
        let text = read(
            &file,
            &mut self.target_bytes[index],
            ROOT_OUTPUT_LIMIT,
            "root-output file",
        )?;
        let path = normalize(Path::new(text.trim()));
        own_out(output, &path).then(|| resolved(&path)).transpose()
    }

    fn reads_unseen_output(
        &self,
        workspace: &Path,
        unit: UnitIdentity<'_>,
        paths: &[String],
    ) -> Result<bool, CiError> {
        let Some(run) = self.run_of(unit).filter(|run| run.undeclared) else {
            return Ok(false);
        };
        let Some(out) = &run.out else {
            return Ok(true);
        };
        for path in paths {
            if resolved(&workspace.join(path))?.starts_with(out) {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn run_of(&self, unit: UnitIdentity<'_>) -> Option<&Run> {
        let UnitIdentity::Fingerprint {
            target,
            configuration,
            hash,
        } = unit
        else {
            return None;
        };
        let run =
            self.outputs
                .linked
                .owned
                .get(&(target, configuration.to_owned(), hash.to_owned()))?;
        self.outputs
            .runs
            .get(&(target, configuration.to_owned(), run.clone()))
    }

    fn unit_source(
        &self,
        workspace: &Path,
        paths: &[String],
        package: Option<&str>,
    ) -> Option<RepoPath> {
        let located: Vec<Located> = paths
            .iter()
            .map(|path| locate(self.repository, workspace, path))
            .collect();
        let named = located.iter().find_map(|path| match path {
            Located::Inside(source) if self.owners.is_target_source(package, source) => {
                Some(source.clone())
            }
            _ => None,
        });
        named.or_else(|| match located.into_iter().next() {
            Some(Located::Inside(source)) => Some(source),
            _ => None,
        })
    }

    pub(in crate::io) fn build_output_text(
        &mut self,
        index: usize,
        file: &Path,
    ) -> Result<String, CiError> {
        if let Some(text) = self.outputs.texts.remove(file) {
            return Ok(text);
        }
        read(
            file,
            &mut self.target_bytes[index],
            SOURCE_TOTAL_LIMIT,
            "build-script output",
        )
    }
}

pub(super) fn resolved(path: &Path) -> Result<PathBuf, CiError> {
    resolve(path).map_err(|error| unresolved(path, &error))
}

fn own_out(output: &Path, recorded: &Path) -> bool {
    let unit = match output.file_name().and_then(|name| name.to_str()) {
        Some("stdout") => output.parent().and_then(Path::parent),
        _ => output.parent(),
    };
    let Some((unit, parent)) = unit.zip(recorded.parent()) else {
        return false;
    };
    recorded.is_absolute()
        && recorded.file_name().is_some_and(|name| name == "out")
        && (normalize(unit) == parent
            || std::fs::canonicalize(unit)
                .ok()
                .zip(std::fs::canonicalize(parent).ok())
                .is_some_and(|(unit, parent)| unit == parent))
}
