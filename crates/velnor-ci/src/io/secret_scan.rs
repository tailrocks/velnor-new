// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsStr;
use std::fs;
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;

use super::current_dir;
use crate::cli::ScanSecretsArgs;
use crate::error::CiError;
use crate::secret_scan::{Allowed, Scan, label};

const FILE_LIMIT: u64 = 32 << 20;

fn tracked(root: &Path) -> Result<Vec<Vec<u8>>, CiError> {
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
    Ok(output
        .stdout
        .split(|byte| *byte == 0)
        .filter(|name| !name.is_empty())
        .map(<[u8]>::to_vec)
        .collect())
}

fn read(root: &Path, name: &[u8]) -> Result<Option<Vec<u8>>, CiError> {
    let file = root.join(OsStr::from_bytes(name));
    let shown = label(name);
    let unreadable =
        |error: std::io::Error| CiError::new(format!("cannot read {shown} to scan it: {error}"));
    let metadata = fs::symlink_metadata(&file).map_err(unreadable)?;
    if !metadata.is_file() {
        return Ok(None);
    }
    if metadata.len() > FILE_LIMIT {
        return Err(CiError::new(format!(
            "{shown} is larger than {FILE_LIMIT} bytes and cannot be scanned; list it under allow if it holds no key"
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
    for name in tracked(&root)? {
        if allowed.covers(&name) {
            scan.skip();
        } else {
            let bytes = read(&root, &name)?.unwrap_or_default();
            scan.record(&name, &bytes);
        }
    }
    scan.finish()
}
