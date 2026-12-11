// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::btree_map::Entry;
use std::path::{Path, PathBuf};

use velnor_rust::{Located, locate, normalize};

use super::super::read_roots::read_only_source_roots;
use super::super::{Audit, REBUILD};
use super::resolved;
use crate::error::CiError;

impl Audit<'_> {
    pub(in crate::io) fn repository_file(&self, workspace: &Path, path: &str) -> bool {
        match locate(self.repository, workspace, path) {
            Located::Inside(source) => !self
                .targets
                .iter()
                .any(|target| Path::new(source.as_str()).starts_with(target.as_str())),
            Located::Repository => true,
            Located::Outside => false,
        }
    }

    pub(in crate::io) fn refuse_unexplained_reads(
        &mut self,
        workspace: &Path,
        index: usize,
        own: Option<&Path>,
        file: &Path,
        paths: &[String],
    ) -> Result<(), CiError> {
        let repository = resolved(self.repository)?;
        let mut foreign = None;
        let mut outside: Vec<(PathBuf, PathBuf)> = Vec::new();
        for path in paths
            .iter()
            .filter(|path| !matches!(locate(self.repository, workspace, path), Located::Outside))
        {
            let full = resolved(&workspace.join(path))?;
            if self
                .outputs
                .runs
                .values()
                .filter_map(|run| run.out.as_ref())
                .any(|out| Some(out.as_path()) != own && full.starts_with(out))
            {
                foreign = Some(normalize(&workspace.join(path)));
                break;
            }
            if !full.starts_with(&repository)
                && self.repository_file(workspace, path)
                && !own.is_some_and(|out| full.starts_with(out))
            {
                outside.push((normalize(&workspace.join(path)), full));
            }
        }
        if let Some(path) = foreign {
            return Err(CiError::new(format!(
                "{} names {}, which lies in the build-script output directory of another package's build: a package cannot read the OUT_DIR of another package, rebuild without that read",
                file.display(),
                path.display()
            )));
        }
        for path in paths
            .iter()
            .filter(|path| matches!(locate(self.repository, workspace, path), Located::Outside))
        {
            let full = normalize(&workspace.join(path));
            let real = resolved(&full)?;
            if !own.is_some_and(|out| real.starts_with(out)) {
                outside.push((full.clone(), full));
            }
        }
        if outside.is_empty() {
            return Ok(());
        }
        let roots = match self.outputs.read_only.entry(index) {
            Entry::Occupied(known) => known.into_mut(),
            Entry::Vacant(slot) => slot.insert(read_only_source_roots(workspace)?),
        };
        let Some((named, read)) = outside
            .iter()
            .find(|(_, read)| !roots.iter().any(|root| read.starts_with(root)))
        else {
            return Ok(());
        };
        let link = if named == read {
            String::new()
        } else {
            format!(", a link to {}", read.display())
        };
        Err(CiError::new(format!(
            "{} names {}{link}, which is outside the repository, in no build-script output directory and in no read-only source root (the source directory of a locked package, the Rust sysroot); the target was built in another environment or a build reads a file this audit cannot see: rebuild every observed target in this checkout through {REBUILD}",
            file.display(),
            named.display()
        )))
    }
}
