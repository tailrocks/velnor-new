// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::super::{api_url, http, read_limited, token};
use crate::cli_image::ImageVerifyPinnedArgs;
use crate::error::CiError;
use crate::image_deploy::verify_pinned::verify as verify_evidence;

pub(super) fn verify(args: &ImageVerifyPinnedArgs) -> Result<String, CiError> {
    let github = http::HttpGitHub::new(api_url(), token()?, http::DEFAULT_TIMEOUT);
    verify_evidence(&github, args, |size| {
        let mut response = github.open_asset(&format!(
            "/repos/{}/actions/artifacts/{}/zip",
            args.repo, args.artifact_id
        ))?;
        read_limited(&mut response, size)
            .map_err(|error| CiError::new(format!("cannot read pinned artifact: {error}")))
    })?;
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
