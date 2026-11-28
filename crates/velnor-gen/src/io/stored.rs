// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::path::Path;

use velnor_model::{RepoPath, lf_normalized};

use super::{Error, program};

const REGULAR_MODES: [&[u8]; 2] = [b"100644", b"100755"];
const MERGED_STAGE: &[u8] = b"0";

fn index_blob(root: &Path, path: &RepoPath) -> Result<Vec<u8>, Error> {
    let entry = program(
        root,
        "git",
        &[
            OsStr::new("--literal-pathspecs"),
            OsStr::new("ls-files"),
            OsStr::new("-s"),
            OsStr::new("-z"),
            OsStr::new("--"),
            OsStr::new(path.as_str()),
        ],
    )?;
    let mut fields = entry
        .split(|byte| *byte == b'\t')
        .next()
        .unwrap_or_default()
        .split(|byte| *byte == b' ');
    let (mode, _, stage) = (fields.next(), fields.next(), fields.next());
    if !mode.is_some_and(|mode| REGULAR_MODES.contains(&mode)) || stage != Some(MERGED_STAGE) {
        return Err(Error::StoredBytes(path.clone()));
    }
    let spec = OsString::from(format!(":{path}"));
    program(
        root,
        "git",
        &[OsStr::new("cat-file"), OsStr::new("blob"), &spec],
    )
}

pub(super) fn stored_bytes(
    root: &Path,
    files: &mut BTreeMap<RepoPath, Vec<u8>>,
    listed: &[RepoPath],
) -> Result<(), Error> {
    for path in listed {
        let Some(bytes) = files.get_mut(path) else {
            continue;
        };
        let blob = index_blob(root, path)?;
        if lf_normalized(&blob) != lf_normalized(bytes) {
            return Err(Error::StoredBytes(path.clone()));
        }
        *bytes = blob;
    }
    Ok(())
}
