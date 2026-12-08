// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use velnor_model::{InputKey, InputOwner};
use velnor_rust::{Located, locate};

use super::{Audit, UnitIdentity, dep_info_paths, modified, read};
use crate::error::CiError;
use crate::io::SOURCE_LIMIT;

impl Audit<'_> {
    pub(in crate::io::audit) fn record_foreign_dep_info(
        &mut self,
        indices: &[usize],
        file: &Path,
    ) -> Result<(), CiError> {
        let Some(&budget) = indices.first() else {
            return Ok(());
        };
        if std::fs::symlink_metadata(file).is_ok_and(|metadata| metadata.is_symlink()) {
            return Err(CiError::new(format!(
                "{} is a symbolic link below a declared nested target directory; Cargo writes dep-info files in place, so the audit does not follow it",
                file.display()
            )));
        }
        let text = read(
            file,
            &mut self.target_bytes[budget],
            SOURCE_LIMIT,
            "dep-info file",
        )?;
        let paths = dep_info_paths(&text);
        if paths.is_empty() {
            return Ok(());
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
            self.attribute_foreign_paths(&base, &paths, &members);
            recorded = true;
        }
        if recorded {
            self.units += 1;
        }
        Ok(())
    }

    fn attribute_foreign_paths(
        &mut self,
        base: &Path,
        paths: &[String],
        members: &[velnor_rust::Owner<'_>],
    ) {
        for path in paths {
            let source = match locate(self.repository, base, path) {
                Located::Inside(source) if self.tracked.contains(&source) => Some(source),
                _ => None,
            };
            let canonical =
                std::fs::canonicalize(base.join(path))
                    .ok()
                    .and_then(|path| match locate(self.repository, &path, "") {
                        Located::Inside(source) if self.tracked.contains(&source) => Some(source),
                        _ => None,
                    });
            for source in source.into_iter().chain(canonical) {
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
