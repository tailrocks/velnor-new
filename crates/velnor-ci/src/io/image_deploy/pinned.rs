// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::super::handoff::unique;
use super::super::{api_url, http, ranged, read_limited, token};
use crate::cli_image::ImageVerifyPinnedArgs;
use crate::error::CiError;
use crate::image_deploy::verify_pinned::verify as verify_evidence;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::path::Path;

pub(super) fn verify(args: &ImageVerifyPinnedArgs) -> Result<String, CiError> {
    let github = http::HttpGitHub::new(api_url(), token()?, http::DEFAULT_TIMEOUT);
    let bytes = verify_evidence(&github, args, |size| {
        let scratch = std::env::temp_dir().join(unique(".velnor-pinned"));
        let file = ranged::unlinked(&scratch).map_err(CiError::new)?;
        github.download(
            &format!(
                "/repos/{}/actions/artifacts/{}/zip",
                args.repo, args.artifact_id
            ),
            "application/vnd.github+json",
            size,
            http::DEFAULT_TIMEOUT,
            &file,
        )?;
        read_limited(file, size)
            .map_err(|error| CiError::new(format!("cannot read pinned artifact: {error}")))
    })?;
    stage(&args.out, &args.binary, &bytes)?;
    Ok(format!(
        "verified source {} pinned checkout {} tree {} image run {} CI run {} artifact {} archive {} binary {}={} (GitHub run metadata does not attest the runtime checkout)\n",
        args.source_sha,
        args.checkout_sha,
        args.tree_sha,
        args.image_run_id,
        args.ci_run_id,
        args.artifact_id,
        args.archive_sha256,
        args.binary,
        args.binary_sha256
    ))
}

pub fn stage(out: &Path, name: &str, bytes: &[u8]) -> Result<(), CiError> {
    if name.is_empty()
        || matches!(name, "." | "..")
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
    {
        return Err(CiError::new("invalid pinned binary name"));
    }
    fs::DirBuilder::new()
        .mode(0o700)
        .create(out)
        .map_err(|error| CiError::new(format!("cannot create {}: {error}", out.display())))?;
    let target = out.join(name);
    let result = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&target)
        .and_then(|mut file| file.write_all(bytes));
    if let Err(error) = result {
        let _ = fs::remove_file(&target);
        let _ = fs::remove_dir(out);
        return Err(CiError::new(format!(
            "cannot stage {}: {error}",
            target.display()
        )));
    }
    Ok(())
}
