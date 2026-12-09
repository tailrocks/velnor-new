// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io;
use std::path::{Path, PathBuf};

use velnor_model::MBX_TOOL;

use super::COMMAND;
use crate::exec::ExecError;

fn not_installed(detail: &str) -> ExecError {
    ExecError::Invalid(format!(
        "mise policy: tool '{MBX_TOOL}' is not installed in the tools store{detail}"
    ))
}

fn resolve(
    canonical: &impl Fn(&Path) -> io::Result<PathBuf>,
    path: &Path,
) -> Result<PathBuf, ExecError> {
    canonical(path).map_err(|source| ExecError::io(format!("resolve {}", path.display()), source))
}

fn absolute(text: &str) -> Option<PathBuf> {
    let path = PathBuf::from(text);
    (path.is_absolute() && !text.contains(['\n', '\r'])).then_some(path)
}

/// Picks the executable that `mise which mbx` names, given what `mise where
/// mr-boxington` printed, and returns its canonical path. The single check is
/// canonical containment: the tool's root must resolve inside the store and the
/// candidate must resolve inside that root.
pub(super) fn locate_pinned(
    where_out: &str,
    which_out: &str,
    store: &[&Path],
    canonical: impl Fn(&Path) -> io::Result<PathBuf>,
) -> Result<PathBuf, ExecError> {
    let (where_out, which_out) = (where_out.trim(), which_out.trim());
    let Some(root) = absolute(where_out) else {
        return Err(not_installed(&format!(" ({where_out:?})")));
    };
    if which_out.is_empty() {
        return Err(not_installed(&format!(" (mise cannot resolve {COMMAND})")));
    }
    let Some(listed) = absolute(which_out) else {
        return Err(ExecError::Invalid(format!(
            "mise policy: {COMMAND} resolves to {which_out:?}, not an absolute path"
        )));
    };
    let real_root = match canonical(&root) {
        Err(source) if source.kind() == io::ErrorKind::NotFound => {
            return Err(not_installed(&format!(" ({where_out})")));
        }
        found => {
            found.map_err(|source| ExecError::io(format!("resolve {}", root.display()), source))?
        }
    };
    let mut real_store = Vec::with_capacity(store.len());
    for directory in store {
        real_store.push(resolve(&canonical, directory)?);
    }
    if !real_store
        .iter()
        .any(|directory| real_root.starts_with(directory))
    {
        return Err(ExecError::Invalid(format!(
            "mise policy: tool '{MBX_TOOL}' root {where_out} resolves to {} outside the read-only tools store",
            real_root.display()
        )));
    }
    let real = resolve(&canonical, &listed)?;
    if !real.starts_with(&real_root) {
        return Err(ExecError::Invalid(format!(
            "mise policy: {COMMAND} {which_out} is not provided by tool '{MBX_TOOL}' under {where_out}"
        )));
    }
    Ok(real)
}

#[cfg(test)]
mod tests;
