// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::io::Read;
use std::path::Path;
use std::process::Command;

use velnor_model::RepoPath;

use super::current_dir;
use crate::cli::ScanSecretsArgs;
use crate::error::CiError;
use crate::secret_scan::{Allowed, Scan};

const FILE_LIMIT: u64 = 32 << 20;

fn tracked(root: &Path) -> Result<Vec<RepoPath>, CiError> {
    let output = Command::new("git")
        .arg("-C")
        .arg(root)
        .args(["ls-files", "-z", "--cached"])
        .output()
        .map_err(|error| CiError::new(format!("cannot run git: {error}")))?;
    if !output.status.success() {
        return Err(CiError::new(format!(
            "git ls-files failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(|name| {
            let text = String::from_utf8_lossy(name).into_owned();
            RepoPath::new(text.clone())
                .map_err(|_| CiError::new(format!("cannot scan the tracked path {text:?}")))
        })
        .collect()
}

fn read(root: &Path, path: &RepoPath) -> Result<Option<Vec<u8>>, CiError> {
    let file = root.join(path.as_str());
    let unreadable =
        |error: std::io::Error| CiError::new(format!("cannot read {path} to scan it: {error}"));
    let metadata = fs::symlink_metadata(&file).map_err(unreadable)?;
    if !metadata.is_file() {
        return Ok(None);
    }
    if metadata.len() > FILE_LIMIT {
        return Err(CiError::new(format!(
            "{path} is larger than {FILE_LIMIT} bytes and cannot be scanned; list it under allow if it holds no key"
        )));
    }
    let mut bytes = Vec::new();
    fs::File::open(&file)
        .and_then(|handle| handle.take(FILE_LIMIT + 1).read_to_end(&mut bytes))
        .map_err(unreadable)?;
    Ok(Some(bytes))
}

pub(super) fn run(args: &ScanSecretsArgs) -> Result<String, CiError> {
    let allowed = Allowed::parse(&args.allow)?;
    let root = current_dir()?;
    let mut scan = Scan::default();
    for path in tracked(&root)? {
        if allowed.covers(&path) {
            scan.record(path, &[], &allowed);
        } else if let Some(bytes) = read(&root, &path)? {
            scan.record(path, &bytes, &allowed);
        }
    }
    scan.finish()
}
