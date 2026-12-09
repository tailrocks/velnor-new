// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};

use velnor_model::{InputKey, InputOwner};
use velnor_rust::{Located, dep_info_paths, locate, rerun_if_changed};

use super::{Audit, UnitIdentity, modified, read};
use crate::error::CiError;
use crate::io::SOURCE_LIMIT;

impl Audit<'_> {
    /// Dep-info that a Cargo nested below a declared target root wrote. Absolute prerequisites are
    /// credited to every member of the audited workspace, as for the root's own units. A relative
    /// one is resolved from the nearest project directory above the file, and refused when that
    /// directory cannot be found or the path is a tracked repository file.
    pub(in crate::io::audit) fn record_foreign_dep_info(
        &mut self,
        indices: &[usize],
        file: &Path,
        root: &Path,
    ) -> Result<(), CiError> {
        let Some(&budget) = indices.first() else {
            return Ok(());
        };
        refuse_symlink(file)?;
        let text = read(
            file,
            &mut self.target_bytes[budget],
            SOURCE_LIMIT,
            "dep-info file",
        )?;
        let (relative, paths): (Vec<String>, Vec<String>) = dep_info_paths(&text)
            .into_iter()
            .partition(|path| Path::new(path).is_relative());
        if paths.is_empty() && relative.is_empty() {
            return refuse_unparsed(file, &text);
        }
        self.refuse_tracked_relative(file, root, &relative)?;
        if paths.is_empty() {
            return Ok(());
        }
        if is_build_script(file) {
            self.refuse_repository_script(file, &paths)?;
        }
        let built = modified(file)?;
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

    /// The output of a build script that ran in a nested Cargo. The audit does not credit its
    /// `rerun-if-changed` lines, so it refuses one that names the repository by absolute path. A
    /// relative path belongs to the script's own package, which a nested registry crate keeps
    /// outside the repository; a script of the repository itself fails in
    /// `refuse_repository_script`.
    pub(in crate::io::audit) fn record_foreign_build_output(
        &mut self,
        indices: &[usize],
        file: &Path,
    ) -> Result<(), CiError> {
        let Some(&budget) = indices.first() else {
            return Ok(());
        };
        refuse_symlink(file)?;
        let text = read(
            file,
            &mut self.target_bytes[budget],
            SOURCE_LIMIT,
            "nested build-script output",
        )?;
        let named = rerun_if_changed(&text).into_iter().find(|path| {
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

    fn refuse_tracked_relative(
        &self,
        file: &Path,
        root: &Path,
        relative: &[String],
    ) -> Result<(), CiError> {
        if relative.is_empty() {
            return Ok(());
        }
        let projects = project_directories(root);
        if projects.is_empty() {
            return Err(CiError::new(format!(
                "{} names the relative path {}, and {} holds no project with a Cargo.toml that says what it is relative to",
                file.display(),
                relative[0],
                root.display()
            )));
        }
        for path in relative {
            for project in &projects {
                if matches!(
                    locate(self.repository, project, path),
                    Located::Inside(source) if self.tracked.contains(&source)
                ) {
                    return Err(CiError::new(format!(
                        "{} names the tracked file {path}, relative to {}; the audit does not credit relative nested dep-info",
                        file.display(),
                        project.display()
                    )));
                }
            }
        }
        Ok(())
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

fn refuse_symlink(file: &Path) -> Result<(), CiError> {
    if std::fs::symlink_metadata(file).is_ok_and(|metadata| metadata.is_symlink()) {
        return Err(CiError::new(format!(
            "{} is a symbolic link below a declared nested target directory; Cargo writes these files in place, so the audit does not follow it",
            file.display()
        )));
    }
    Ok(())
}

fn is_build_script(file: &Path) -> bool {
    file.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with("build_script_"))
}

/// The directories of a nested target root that a relative dep-info path can be relative to: the
/// root itself and its immediate children that hold a `Cargo.toml` (trybuild writes its generated
/// project to `<root>/<name>/`).
fn project_directories(root: &Path) -> Vec<PathBuf> {
    let children = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path());
    std::iter::once(root.to_path_buf())
        .chain(children)
        .filter(|directory| directory.join("Cargo.toml").is_file())
        .collect()
}

/// Dep-info with no prerequisites is empty, or has a `target:` line and nothing after it.
fn refuse_unparsed(file: &Path, text: &str) -> Result<(), CiError> {
    let target_line = text
        .lines()
        .any(|line| !line.starts_with('#') && line.contains(':'));
    if text.trim().is_empty() || target_line {
        return Ok(());
    }
    Err(CiError::new(format!(
        "{} is not dep-info, and sits below a declared nested target directory",
        file.display()
    )))
}
