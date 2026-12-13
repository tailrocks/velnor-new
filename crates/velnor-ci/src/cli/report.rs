// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use clap::Args;

#[derive(Debug, Args)]
pub struct ReportArgs {
    #[arg(long, help = "Directory of downloaded lane metrics to check")]
    pub check: Option<PathBuf>,
    #[arg(
        long,
        requires = "check",
        value_name = "NAME",
        help = "Publish the verdict as a completed check run with this name (red on waste) and exit 0 on waste; needs GITHUB_TOKEN with checks: write"
    )]
    pub check_run: Option<String>,
}
