// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use clap::{Args, Subcommand};
use velnor_release::{FormulaName, TapRepo, is_valid_tag_ref};

use crate::error::CiError;
use crate::release::PlainName;

#[derive(Debug, Subcommand)]
pub enum HomebrewCommand {
    #[command(
        about = "Read .velnor/homebrew.toml in a tap checkout and, for one formula and tag or for the newest release of every formula, verify the release of its source repository (attestations and digests against one commit, and the macOS binaries) and write each changed Formula/<name>.rb into a candidate directory, never into the checkout. Reads GITHUB_TOKEN, GITHUB_REPOSITORY (the tap), GITHUB_API_URL, GITHUB_OUTPUT (appends any_changed=true or any_changed=false) and VELNOR_GH_VERSION. Every archive is attested for the repository, the signer workflow, the tagged commit as source digest and the same commit as signer digest, and for no particular ref, so the tag protection of the source repository is what binds a tag to its commit. Exit 1 when any formula fails"
    )]
    Update(UpdateArgs),
    #[command(
        about = "In a pull request check of a tap, repeat the verification and rendering of update for the tag that the url of every changed Formula/<name>.rb names, and require byte equality; refuse anything the updater would not write. Reads .velnor/homebrew.toml and the formulas from the git objects of the pull request merge commit (HEAD, its first parent is the base), never from the working tree. Reads GITHUB_TOKEN, GITHUB_REPOSITORY (the tap), GITHUB_API_URL, GITHUB_EVENT_PATH, GITHUB_OUTPUT (appends formula-<name>=changed, tap, tap_dir, linux_packages and detect_record) and VELNOR_GH_VERSION. Runs no brew. Preview formulas are deferred: a changed formula of the preview channel is refused until they are supported. Prints no formula changed when no formula changed. Exit 1 when any check fails"
    )]
    Verify(VerifyArgs),
    #[command(
        about = "Run the version detection of Homebrew over the urls in a record that verify wrote, with brew ruby, and exit 1 when a detected version differs from the expected one"
    )]
    CheckDetectedVersions(CheckDetectedArgs),
    #[command(
        about = "Open or update one auto-merging pull request per changed Formula/<name>.rb in a candidate directory as the tap bot App. Reads GITHUB_TOKEN (the tap bot installation token), GITHUB_REPOSITORY, GITHUB_SERVER_URL, GITHUB_API_URL and GITHUB_GRAPHQL_URL. Exit 1 when any formula fails"
    )]
    Propose(ProposeArgs),
    #[command(
        about = "Start the update-formula workflow of a tap: read the default branch of the tap with GET /repos/<tap> and the state of the workflow with GET /repos/<tap>/actions/workflows/update-formula.yml, enable it with PUT .../enable only when GitHub disabled it for inactivity, then POST .../dispatches with that ref and the inputs formula and tag. Reads GITHUB_TOKEN, which must be a token of an App with actions: write on the tap"
    )]
    Dispatch(DispatchArgs),
}

#[derive(Debug, Args)]
pub struct DispatchArgs {
    #[arg(
        long,
        value_name = "OWNER/HOMEBREW-NAME",
        value_parser = parse_dispatch_tap,
        help = "Tap repository as owner/homebrew-name"
    )]
    pub tap: TapRepo,
    #[arg(
        long,
        value_name = "NAME",
        value_parser = FormulaName::parse,
        help = "Formula name in the tap"
    )]
    pub formula: FormulaName,
    #[arg(
        long,
        value_name = "TAG",
        value_parser = parse_dispatch_tag,
        help = "Release tag of the source repository"
    )]
    pub tag: PlainName,
}

fn parse_dispatch_tap(text: &str) -> Result<TapRepo, CiError> {
    TapRepo::parse(text).ok_or_else(|| {
        CiError::new("tap must be owner/homebrew-name with a homebrew- repository prefix")
    })
}

fn parse_dispatch_tag(text: &str) -> Result<PlainName, CiError> {
    let tag = PlainName::tag(text)?;
    if !is_valid_tag_ref(tag.as_str()) {
        return Err(CiError::new(format!(
            "tag {text:?} is not a valid Git tag ref"
        )));
    }
    Ok(tag)
}

#[derive(Debug, Args)]
pub struct ProposeArgs {
    #[arg(
        long = "candidate-dir",
        value_name = "DIR",
        help = "The directory holding Formula/<name>.rb files produced by update; the default is candidate under the system temporary directory"
    )]
    pub candidate_dir: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct VerifyArgs {
    #[arg(
        long,
        required = true,
        value_name = "NAMES",
        help = "Comma-separated formula names that the generated formula-check.yml has brew steps for; may be empty"
    )]
    pub gated: String,
    #[arg(
        long = "stage-taps-under",
        value_name = "DIR",
        help = "The Homebrew taps folder; after every check passed, creates <DIR>/<owner>/homebrew-<suffix>/Formula/<name>.rb, in lower case, holding the verified bytes of each changed formula; the tap directory must not exist"
    )]
    pub stage_taps_under: Option<PathBuf>,
    #[arg(
        long = "detect-record",
        value_name = "FILE",
        help = "Write the urls and expected versions of the verified stable formulas to this JSON file for check-detected-versions; RUNNER_TEMP must be set to an absolute path, and FILE must be inside it without '..' or symlinks"
    )]
    pub detect_record: Option<PathBuf>,
}

#[derive(Debug, Args)]
pub struct CheckDetectedArgs {
    #[arg(long, value_name = "FILE", help = "The record that verify wrote")]
    pub record: PathBuf,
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
