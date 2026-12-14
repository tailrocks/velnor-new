// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use clap::Args;
use velnor_release::{PreviewVersion, TapRepo};

use crate::github::Repo;
use crate::release_preview::{parse_preview_repo, preview_commit};

#[derive(Debug, Args)]
pub struct PreviewVersionArgs {
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "SHA",
        help = "Full SHA of the commit to version"
    )]
    pub commit: String,
    #[arg(
        long = "package",
        required = true,
        help = "A package of the family; repeat"
    )]
    pub packages: Vec<String>,
    #[arg(required = true, help = "Output files of cargo metadata --no-deps")]
    pub metadata: Vec<PathBuf>,
}

#[derive(Debug, Args)]
pub struct PreviewStatusArgs {
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "OWNER/NAME",
        value_parser = parse_preview_repo,
        help = "Repository as owner/name"
    )]
    pub repo: Repo,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "SHA",
        help = "Full SHA of the commit"
    )]
    pub commit: String,
    #[arg(
        allow_hyphen_values = true,
        long = "archive",
        required = true,
        value_delimiter = ',',
        value_name = "FILE",
        value_parser = clap::builder::NonEmptyStringValueParser::new(),
        help = "Archive asset name to require; repeat or separate with commas"
    )]
    pub archives: Vec<String>,
}

#[derive(Debug, Args)]
pub struct PreviewTagArgs {
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "OWNER/NAME",
        value_parser = parse_preview_repo,
        help = "Repository as owner/name"
    )]
    pub repo: Repo,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "SHA",
        help = "Full SHA of the commit"
    )]
    pub commit: String,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_parser = parse_preview_version,
        help = "Preview version <MAJOR>.<MINOR>.<PATCH>-preview.<n>+<sha7>"
    )]
    pub version: PreviewVersion,
    #[arg(
        allow_hyphen_values = true,
        long = "archive",
        required = true,
        value_delimiter = ',',
        value_name = "FILE",
        value_parser = clap::builder::NonEmptyStringValueParser::new(),
        help = "Archive asset name to require; repeat or separate with commas"
    )]
    pub archives: Vec<String>,
}

#[derive(Debug, Args)]
pub struct PrunePreviewsArgs {
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "OWNER/NAME",
        value_parser = parse_preview_repo,
        help = "Repository as owner/name"
    )]
    pub repo: Repo,
    #[arg(
        long,
        value_parser = clap::value_parser!(u8).range(1..=100),
        help = "Number of newest preview releases to keep"
    )]
    pub keep: u8,
    #[arg(
        allow_hyphen_values = true,
        long = "keep-tag",
        value_name = "TAG",
        value_parser = parse_keep_tag,
        help = "Preview tag preview-<sha> to keep; repeat"
    )]
    pub keep_tags: Vec<String>,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "OWNER/HOMEBREW-NAME",
        value_parser = parse_tap_repo,
        help = "Homebrew tap repository as owner/homebrew-name whose referenced preview tags must not be deleted"
    )]
    pub tap: Option<TapRepo>,
}

fn parse_preview_version(text: &str) -> Result<PreviewVersion, String> {
    PreviewVersion::parse(text).map_err(|error| error.to_string())
}

fn parse_keep_tag(text: &str) -> Result<String, String> {
    if preview_commit(text).is_some() {
        Ok(text.to_owned())
    } else {
        Err(format!(
            "preview tag {text:?} must be preview- followed by 40 lowercase hex characters"
        ))
    }
}

fn parse_tap_repo(text: &str) -> Result<TapRepo, String> {
    TapRepo::parse(text).ok_or_else(|| format!("tap {text:?} must be <owner>/homebrew-<name>"))
}
