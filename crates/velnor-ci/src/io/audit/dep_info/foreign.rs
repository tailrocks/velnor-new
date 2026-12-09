// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use velnor_model::{InputKey, InputOwner};
use velnor_rust::{Located, dep_info_paths, locate, rerun_if_changed};

mod evidence;
mod relative;

use super::{Audit, UnitIdentity};
use crate::error::CiError;
use crate::io::units::build_package;
use relative::{climbs, is_external_package, lies_inside_project};

impl Audit<'_> {
    pub(in crate::io::audit) fn record_foreign_dep_info(
        &mut self,
        indices: &[usize],
        file: &Path,
        root: &Path,
    ) -> Result<(), CiError> {
        let Some(&budget) = indices.first() else {
            return Ok(());
        };
        let (text, built) = evidence::dep_info(file, &mut self.target_bytes[budget])?;
        let (relative, paths): (Vec<String>, Vec<String>) = dep_info_paths(&text)
            .into_iter()
            .partition(|path| Path::new(path).is_relative());
        refuse_unproven_relative(file, root, &relative)?;
        if paths.is_empty() {
            return Ok(());
        }
        if is_build_script(file) {
            self.refuse_repository_script(file, &paths)?;
        }
        let mut recorded = false;
        for index in indices {
            let base = self.roots[*index].clone();
            if !self
                .changed_inputs(&base, &paths, built, file, false, 1)?
                .is_empty()
            {
                self.stale.push(file.display().to_string());
                continue;
            }
            self.refuse_unexplained_reads(&base, *index, UnitIdentity::BuildScript, file, &paths)?;
            let members = self
                .owners
                .workspace_members(&self.workspace_manifests[*index])
                .to_vec();
            for member in &members {
                self.credit(member, &base, &paths, false);
            }
            self.attribute_foreign_paths(&paths, &members);
            recorded = true;
        }
        if recorded {
            self.units += 1;
        }
        Ok(())
    }

    pub(in crate::io::audit) fn record_foreign_build_output(
        &mut self,
        indices: &[usize],
        file: &Path,
        root: &Path,
    ) -> Result<(), CiError> {
        let Some(&budget) = indices.first() else {
            return Ok(());
        };
        let text = evidence::build_output(file, &mut self.target_bytes[budget])?;
        let changed = rerun_if_changed(&text);
        let external = match build_package(file) {
            Some(package) => is_external_package(root, &package)?,
            None => false,
        };
        if let Some(path) = changed
            .iter()
            .filter(|path| Path::new(path).is_relative())
            .find(|path| climbs(path) || !external)
        {
            return Err(CiError::new(format!(
                "{} declares the relative rerun-if-changed={path}, and the audit cannot prove that its package is outside the repository; the audit does not credit nested build scripts",
                file.display()
            )));
        }
        let named = changed.into_iter().find(|path| {
            Path::new(path).is_absolute()
                && !matches!(
                    locate(self.repository, Path::new("/"), path),
                    Located::Outside
                )
        });
        match named {
            Some(path) => Err(CiError::new(format!(
                "{} declares rerun-if-changed={path}, a path in the repository, below a declared nested target directory; the audit does not credit nested build scripts",
                file.display()
            ))),
            None => Ok(()),
        }
    }

    fn refuse_repository_script(&self, file: &Path, paths: &[String]) -> Result<(), CiError> {
        let source = paths.iter().find(|path| {
            matches!(
                locate(self.repository, Path::new("/"), path),
                Located::Inside(source) if self.tracked.contains(&source)
            )
        });
        match source {
            Some(path) => Err(CiError::new(format!(
                "{} compiles the tracked build script {path} below a declared nested target directory; the audit does not credit nested build scripts",
                file.display()
            ))),
            None => Ok(()),
        }
    }

    fn attribute_foreign_paths(&mut self, paths: &[String], members: &[velnor_rust::Owner<'_>]) {
        for path in paths {
            if let Located::Inside(source) = locate(self.repository, Path::new("/"), path)
                && self.tracked.contains(&source)
            {
                for member in members {
                    self.found
                        .entry(InputKey::Path(source.clone()))
                        .or_default()
                        .insert(InputOwner::at(
                            member.name().clone(),
                            member.manifest().clone(),
                        ));
                }
            }
        }
    }
}

fn is_build_script(file: &Path) -> bool {
    file.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("build_script_"))
}

fn refuse_unproven_relative(file: &Path, root: &Path, relative: &[String]) -> Result<(), CiError> {
    for path in relative {
        if !lies_inside_project(root, file, path)? {
            return Err(CiError::new(format!(
                "{} names the relative path {path}, which does not resolve to a file inside the one project of {} that owns this unit; the audit does not credit it",
                file.display(),
                root.display()
            )));
        }
    }
    Ok(())
}
