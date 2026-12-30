// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0
// SPDX-FileContributor: tailrocks/velnor-legacy@1b9fc0388925d21ff44ba1be5027684c38c8e4c9 crates/velnor-runner/src/executor.rs

use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::inputs::{CacheInputs, invalid};
use super::nest::nested_replaceable;
use super::scope::{self, CacheAccess};
use crate::broker::cache::{CacheOwner, sha256_hex};
use crate::exec::{ExecError, StepContext};
use crate::job_path::{JobRoots, clean_cur};
use crate::native::Umask;

pub(super) struct Plan {
    pub(super) root: PathBuf,
    pub(super) owner: CacheOwner,
    pub(super) access: CacheAccess,
    pub(super) roots: Vec<PathBuf>,
    pub(super) job: Arc<JobRoots>,
    pub(super) umask: Umask,
    pub(super) version: String,
    pub(super) inputs: CacheInputs,
}

fn resolve(path: &str, workspace: &Path, home: Option<&str>) -> Result<PathBuf, ExecError> {
    let expanded = match path.strip_prefix('~') {
        Some(rest) if rest.is_empty() || rest.starts_with('/') => {
            let home = home.ok_or_else(|| invalid("cannot expand '~' without HOME"))?;
            PathBuf::from(format!("{home}{rest}"))
        }
        _ => PathBuf::from(path),
    };
    Ok(clean_cur(&workspace.join(expanded)))
}

fn portable(path: &str, temp: &Path, workspace: &Path) -> String {
    for (base, marker) in [(temp, "\0runner.temp"), (workspace, "\0workspace")] {
        if let Ok(rest) = Path::new(path).strip_prefix(base) {
            return format!("{marker}/{}", rest.display());
        }
    }
    path.to_owned()
}

impl Plan {
    pub(super) fn new(
        root: PathBuf,
        owner: CacheOwner,
        umask: Umask,
        ctx: &StepContext<'_>,
        inputs: CacheInputs,
    ) -> Result<Self, ExecError> {
        let home = ctx
            .env
            .get("HOME")
            .cloned()
            .or_else(|| std::env::var("HOME").ok());
        let roots = inputs
            .paths
            .iter()
            .map(|path| resolve(path, ctx.workspace, home.as_deref()))
            .collect::<Result<Vec<_>, _>>()?;
        let declared: Vec<String> = inputs
            .paths
            .iter()
            .map(|path| portable(path, ctx.temp, ctx.workspace))
            .collect();
        Ok(Self {
            root,
            owner,
            access: scope::cache_access(ctx.job)?,
            roots,
            job: Arc::clone(&ctx.roots),
            umask,
            version: sha256_hex(&declared.join("\n")),
            inputs,
        })
    }

    pub(super) fn confine(&self) -> Result<(), String> {
        for (index, (declared, path)) in self.inputs.paths.iter().zip(&self.roots).enumerate() {
            match nested_replaceable(&self.roots, index, &self.job) {
                Ok(true) => continue,
                Ok(false) => {}
                Err(error) => {
                    return Err(format!("the path input '{declared}' reaches {error}"));
                }
            }
            if let Err(error) = self.job.slot(path, false) {
                return Err(format!("the path input '{declared}' reaches {error}"));
            }
        }
        Ok(())
    }

    pub(super) fn has_existing_root(&self) -> Result<bool, String> {
        for (declared, path) in self.inputs.paths.iter().zip(&self.roots) {
            match self.job.exists(path) {
                Ok(true) => return Ok(true),
                Ok(false) => {}
                Err(error) => {
                    return Err(format!("the path input '{declared}' reaches {error}"));
                }
            }
        }
        Ok(false)
    }
}
