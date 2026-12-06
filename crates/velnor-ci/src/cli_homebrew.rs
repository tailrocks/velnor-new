// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use clap::{Args, Subcommand};

#[derive(Debug, Subcommand)]
pub enum HomebrewCommand {
    #[command(
        about = "Read .velnor/homebrew.toml in a tap checkout and, for one formula and tag or for the newest release of every formula, verify the release of its source repository (attestations and digests against one commit, and the macOS binaries) and write each changed Formula/<name>.rb into a candidate directory, never into the checkout. Reads GITHUB_TOKEN, GITHUB_REPOSITORY (the tap), GITHUB_API_URL, GITHUB_OUTPUT (appends any_changed=true or any_changed=false) and VELNOR_GH_VERSION. Every archive is attested for the repository, the signer workflow, the tagged commit as source digest and the same commit as signer digest, and for no particular ref, so the tag protection of the source repository is what binds a tag to its commit. Exit 1 when any formula fails"
    )]
    Update(UpdateArgs),
}

#[derive(Debug, Args)]
pub struct UpdateArgs {
    #[arg(
        long,
        help = "Update only this formula, which .velnor/homebrew.toml must list; empty means every formula"
    )]
    pub formula: Option<String>,
    #[arg(
        long,
        help = "Take this release tag of the source repository instead of the newest one; needs --formula; empty means the newest"
    )]
    pub tag: Option<String>,
    #[arg(
        long = "candidate-dir",
        value_name = "DIR",
        help = "The directory that receives Formula/<name>.rb for each changed formula; it must be absent or empty and outside the checkout; the default is candidate under the system temporary directory"
    )]
    pub candidate_dir: Option<PathBuf>,
}
