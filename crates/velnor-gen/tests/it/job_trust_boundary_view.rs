// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::PathBuf;

const REPOSITORY_PREFIX: &str = "repository/";

pub(crate) const REPOSITORY_WORKFLOWS_ROOT: &str = "VELNOR_TEST_REPOSITORY_WORKFLOWS";

fn repository_workflow_dir() -> PathBuf {
    match std::env::var_os(REPOSITORY_WORKFLOWS_ROOT) {
        Some(root) => PathBuf::from(root),
        None => std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows"),
    }
}

/// The repository root the scripts of an excepted job are read from. The workflows of a sample are copies of the
/// repository's own, so they run the repository's scripts.
pub(crate) fn script_root() -> PathBuf {
    repository_workflow_dir().join("../..")
}

pub(crate) fn workflow_location(id: &str) -> Option<(PathBuf, String)> {
    let (head, file) = id.split_once('/')?;
    let dir = if format!("{head}/") == REPOSITORY_PREFIX {
        repository_workflow_dir()
    } else {
        crate::golden::samples().join(head).join("expected/.github/workflows")
    };
    Some((dir, file.to_owned()))
}

/// Every `*.yml` and `*.yaml` directly in `.github/workflows`, which is what Actions loads, whatever its first line says.
/// A directory or a symlink there is an error: Actions would not load it and a scan must not skip it silently.
pub(crate) fn repository_workflows() -> Result<Vec<(String, PathBuf)>, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    for item in fs::read_dir(repository_workflow_dir())? {
        let item = item?;
        let path = item.path();
        let kind = item.file_type()?;
        let name = item.file_name().to_string_lossy().into_owned();
        if kind.is_symlink() || kind.is_dir() {
            return Err(format!("{name} in .github/workflows is a symlink or a directory; Actions does not load it and the trust scan cannot read it").into());
        }
        if path.extension().is_some_and(|extension| extension == "yml" || extension == "yaml") {
            found.push((format!("{REPOSITORY_PREFIX}{name}"), path));
        }
    }
    found.sort();
    Ok(found)
}

pub(crate) fn all_workflow_files() -> Result<Vec<(String, PathBuf)>, Box<dyn std::error::Error>> {
    let mut found = Vec::new();
    for dir in crate::golden::sample_dirs(&crate::golden::samples())? {
        let Ok(files) = fs::read_dir(dir.join("expected/.github/workflows")) else {
            continue;
        };
        for file in files {
            let path = file?.path();
            let sample = dir.file_name().ok_or("sample")?.to_string_lossy().into_owned();
            let name = path.file_name().ok_or("file")?.to_string_lossy().into_owned();
            found.push((format!("{sample}/{name}"), path));
        }
    }
    found.extend(repository_workflows()?);
    Ok(found)
}
