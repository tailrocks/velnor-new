// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use clap::Args;

use crate::cli_release::app;
use crate::release::PlainName;

#[derive(Debug, Args)]
pub struct PreflightArgs {
    #[arg(long, value_name = "OWNER/NAME", help = "Repository as owner/name")]
    pub repo: String,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "SHA",
        help = "Full SHA of the commit the release gate verified"
    )]
    pub verified_commit: String,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_parser = app,
        help = "Slug of the release App whose bot account opened the release pull request"
    )]
    pub app: PlainName,
    #[arg(
        long = "branch-prefix",
        required = true,
        allow_hyphen_values = true,
        value_name = "PREFIX",
        help = "A pr_branch_prefix of a release-plz root; give one per root"
    )]
    pub branch_prefixes: Vec<String>,
}
