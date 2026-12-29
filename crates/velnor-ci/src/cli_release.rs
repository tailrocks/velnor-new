// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::PathBuf;

use clap::{Args, Subcommand};
use velnor_release::SHARED_BOT_SLUGS;

pub use crate::cli_release_preview::{
    PreviewStatusArgs, PreviewTagArgs, PreviewVersionArgs, PrunePreviewsArgs,
};
use crate::error::CiError;
use crate::macho::{MachoArch, Minos, parse_minos};
use crate::release::PlainName;

#[derive(Debug, Args)]
pub struct ReleaseGateArgs {
    #[arg(long, help = "Repository as owner/name")]
    pub repo: String,
    #[arg(long, help = "Full SHA of the commit that is about to be released")]
    pub sha: String,
    #[arg(
        allow_hyphen_values = true,
        long,
        help = "Required check enforced only on pull requests; repeat for each check"
    )]
    pub pr_only_check: Vec<String>,
}

#[derive(Debug, Subcommand)]
pub enum ReleaseCommand {
    #[command(
        about = "Read what release-plz release -o json printed, one file per Cargo root, and print and write to $GITHUB_OUTPUT one line <package>=<tag> for each package it released (with --repo and --verified-commit, also one line <package>_commit=<sha> for the commit its tag is on, which must be the verified commit itself); exit 1 when a package or a tag appears twice, a package holds anything but ASCII letters, digits, '.', '_' and '-', or a tag holds anything but those and '+' (build metadata)"
    )]
    Record(RecordArgs),
    #[command(
        about = "Publish the draft release of a tag. Check each named file and SHA256SUMS in the directory as sha256sum --check --strict does, find the one draft release with the tag, which the GitHub App's bot must have created, upload the files and SHA256SUMS, and un-draft it only when it holds exactly those files with those digests; with --no-files, name and read no file and un-draft it only when it holds no asset; a file named with --optional-asset is published, and listed in SHA256SUMS, only when it is in the directory, and is skipped with a notice otherwise. Exit 1 before any change on a missing, unlisted or changed file, on a published release or a second draft with the tag, on a draft that the App did not create, and on an asset that is not one of the files. Reads GITHUB_TOKEN, which needs contents: write"
    )]
    Publish(PublishArgs),
    #[command(
        about = "Read-only, before release-plz holds any publishing authority: exit 1 when release-plz release would tag a commit other than the verified one. For each associated pull request whose head branch starts with a given prefix, require it to be merged with its merge commit equal to the verified commit, opened by the --app App bot account, with both its head and base repository this repository and its base branch the default branch. That commit is the last sha on the first page of GET /pulls/{n}/commits with no per_page, the request release-plz sends. Exit 1 when that sha is an ancestor of the verified commit other than the verified commit, and exit 1 when the pull requests, repository, App bot account, that page, or the comparison cannot be read. Reads GITHUB_TOKEN, which needs contents: read and pull-requests: read"
    )]
    Preflight(PreflightArgs),
    #[command(
        about = "Parse each release-plz.toml and exit 1 when any table holds a replace_command or changelog_config key, however the key is written in TOML, or when a file is not valid TOML, or, with --tag-pattern and --repo, when a file's release tag patterns differ from the ones listed for it or the live tag rulesets of the repository do not cover them, or, with --branch-prefix, when a file's pr_branch_prefix differs from the one listed for it, or when a symbolic link or a cargo config that runs a program or holds a credential provider, proxy or CA override sits on the cargo config path of the folder of any file up to the working folder"
    )]
    CheckConfig(CheckConfigArgs),
    #[command(
        about = "Bind one family tag to the verified commit. Read the version of every named package from the cargo metadata files, exit 1 unless they are all one version, replace {{ version }} in the tag pattern with it, create the tag on the verified commit when it does not exist, and exit 1 unless the tag is on the verified commit itself. A published release of the tag on an earlier ancestor commit is no release (build=false); otherwise create the one draft release the tag needs. Print and write to $GITHUB_OUTPUT tag, commit and build. Reads GITHUB_TOKEN, which needs contents: write"
    )]
    FamilyTag(FamilyTagArgs),
    #[command(
        about = "Inside the lead's release pull request, set the version of each --member package of the follower workspace, and its entry in the follower's Cargo.lock and in the lead's Cargo.lock when present, to the version of --lead-package, and move the exact `=` pins on those packages in both workspaces with it. Reads and writes files only, with no network and no cargo. Does nothing when everything already matches. Exit 1 before writing anything on a manifest that is not valid TOML, a version that is not a plain MAJOR.MINOR.PATCH or is inherited from the workspace, a member that is not a package of the follower workspace, a member already ahead of the lead, a pin that is not exact, or a follower without a Cargo.lock"
    )]
    Align(AlignArgs),
    #[command(
        about = "Run the command after -- only when SHA256SUMS in the directory lists the file, as for an optional release asset: SHA256SUMS, not the success of a download, decides whether the file is released. Exit 1 when SHA256SUMS lists the file and it is not in the directory, or when the command fails; skip, with a notice and exit 0, a file SHA256SUMS does not list"
    )]
    VerifyListed(VerifyListedArgs),
    #[command(
        about = "Read a thin Mach-O executable without running it and exit 1 unless it is a macOS executable of --arch with an entry point inside its executable __TEXT segment, declares a minimum macOS version at most --deployment-target, and, for arm64 always and for x86_64 when present, carries a well formed ad-hoc CodeDirectory signature that ends the file and whose page and special-slot SHA-256 hashes match it. The check is integrity against the file, not provenance. With --report-host-runnable, also write host_runnable=true or false to $GITHUB_OUTPUT: true only when this macOS host natively runs the architecture and its macOS version is at least the declared minimum"
    )]
    CheckMacho(CheckMachoArgs),
    #[command(
        about = "Print and write to $GITHUB_OUTPUT version=<cargo version>-preview.<n>+<sha7> for the commit. Read the version of every named package from the cargo metadata files, exit 1 unless they are all one MAJOR.MINOR.PATCH version, and count the commits of --commit with git rev-list --count. Exit 1 unless the checkout is not shallow and HEAD is --commit"
    )]
    PreviewVersion(PreviewVersionArgs),
    #[command(
        about = "Read whether the preview of --commit is published, open or superseded and print and write to $GITHUB_OUTPUT tag and state. State is published for one valid published pre-release preview-<sha> whose tag is on --commit, that holds every --archive, SHA256SUMS, COMMIT and VERSION, and whose VERSION asset is attested by .github/workflows/preview.yml on the default branch at --commit (gh attestation verify through the pinned gh, VELNOR_GH_VERSION; a failed verification exits 1); superseded when no such release exists and --commit is no longer the tip of the default branch; open otherwise. Writes nothing. Reads GITHUB_TOKEN, which needs contents: read and attestations: read"
    )]
    PreviewStatus(PreviewStatusArgs),
    #[command(
        about = "Bind the preview tag preview-<sha> to the commit and open its draft pre-release, after the checks of preview-status. Print and write to $GITHUB_OUTPUT tag and state. Create the tag on --commit when it does not exist, exit 1 unless the tag is on --commit itself, and create the one draft pre-release named --version when no release has the tag. State published (verified like preview-status) or superseded changes nothing. Reads GITHUB_TOKEN, which needs contents: write and attestations: read"
    )]
    PreviewTag(PreviewTagArgs),
    #[command(
        about = "Delete the preview releases beyond the newest --keep, then their tags. A preview is a published pre-release whose tag is preview- and 40 lower-case hex characters. Never touches another release or tag, a tag named by --keep-tag, a preview published in the last 24 hours, or, with --tap, a tag that any file under Formula/ of the tap default branch or of the head of any open pull request of the tap references, or a release that is among the newest --keep or younger than 24 hours; every condition is checked again immediately before each delete. Reads GITHUB_TOKEN, which needs contents: write on --repo and read access to --tap"
    )]
    PrunePreviews(PrunePreviewsArgs),
}

#[derive(Debug, Args)]
pub struct CheckMachoArgs {
    #[arg(help = "The Mach-O executable to check")]
    pub file: PathBuf,
    #[arg(long, value_enum, help = "Architecture the file must have")]
    pub arch: MachoArch,
    #[arg(
        long,
        value_name = "MAJOR.MINOR",
        value_parser = parse_minos,
        help = "Newest minimum macOS version the file may declare"
    )]
    pub deployment_target: Minos,
    #[arg(
        long,
        help = "Also write host_runnable=true|false to $GITHUB_OUTPUT: whether this macOS host natively runs the binary"
    )]
    pub report_host_runnable: bool,
}

#[derive(Debug, Args)]
pub struct VerifyListedArgs {
    #[arg(
        allow_hyphen_values = true,
        long,
        default_value = ".",
        help = "Directory that holds the file and SHA256SUMS"
    )]
    pub dir: PathBuf,
    #[arg(long, value_parser = file_name, help = "Exact name of the file")]
    pub file: PlainName,
    #[arg(
        allow_hyphen_values = true,
        last = true,
        required = true,
        help = "Command to run, with its arguments, when SHA256SUMS lists the file"
    )]
    pub command: Vec<String>,
}

#[derive(Debug, Args)]
pub struct FamilyTagArgs {
    #[arg(long, help = "Repository as owner/name")]
    pub repo: String,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "SHA",
        help = "Full SHA of the commit the release gate verified"
    )]
    pub verified_commit: String,
    #[arg(allow_hyphen_values = true, long, help = "Tag with one {{ version }}")]
    pub tag_pattern: String,
    #[arg(
        allow_hyphen_values = true,
        long,
        help = "The tag that started the run; exit 1 before any request unless it is the tag the package versions name"
    )]
    pub pushed_tag: Option<String>,
    #[arg(
        long,
        help = "Require a MAJOR.MINOR.PATCH version, a stable Homebrew tag form, and non-date Linux x64 archive names"
    )]
    pub require_stable_version: bool,
    #[arg(
        long,
        requires = "require_stable_version",
        help = "The [tap] config dispatches only casks and has no formulas requiring Linux x64 archives"
    )]
    pub tap_casks_only: bool,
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
pub struct AlignArgs {
    #[arg(
        long,
        help = "Root Cargo.toml of the lead workspace, whose release-plz root tags the group"
    )]
    pub lead: PathBuf,
    #[arg(
        long,
        help = "Package of the lead workspace whose version the group takes"
    )]
    pub lead_package: String,
    #[arg(long, help = "Root Cargo.toml of the follower workspace")]
    pub follower: PathBuf,
    #[arg(
        long = "member",
        required = true,
        help = "Package of the follower workspace that belongs to the release group; repeat for each"
    )]
    pub members: Vec<String>,
}

#[derive(Debug, Args)]
pub struct CheckConfigArgs {
    #[arg(required = true, help = "release-plz.toml files to check")]
    pub files: Vec<PathBuf>,
    #[arg(
        allow_hyphen_values = true,
        long = "tag-pattern",
        num_args = 2,
        value_names = ["FILE", "PATTERN"],
        action = clap::ArgAction::Append,
        requires = "repo",
        help = "A git_tag_name pattern the tag rulesets were provisioned for; when given, every file must hold exactly the patterns listed for it"
    )]
    tag_pattern_words: Vec<String>,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "OWNER/NAME",
        requires = "tag_pattern_words",
        help = "With --tag-pattern, the repository whose active tag rulesets must hold a creation, update and deletion rule for every listed pattern"
    )]
    pub repo: Option<String>,
    #[arg(
        allow_hyphen_values = true,
        long = "branch-prefix",
        num_args = 2,
        value_names = ["FILE", "PREFIX"],
        action = clap::ArgAction::Append,
        help = "The pr_branch_prefix the workflow was generated for; when given, every file must hold exactly the prefix listed for it, release-plz-, its default, included"
    )]
    branch_prefix_words: Vec<String>,
    #[arg(
        long,
        help = "Read the Cargo workspace of each file's folder with cargo metadata --no-deps --offline, which runs no repository code, and refuse a released package whose package.publish names a registry other than crates-io, a [[package]] that is not a member of its workspace, or a package that two roots release; needs RUSTUP_TOOLCHAIN"
    )]
    pub manifests: bool,
    #[arg(
        long,
        requires = "manifests",
        help = "With --manifests, also refuse a package whose current version would give a tag git cannot create; only for the job that tags the version already committed"
    )]
    pub released_versions: bool,
}

impl CheckConfigArgs {
    #[must_use]
    pub fn branch_prefixes(&self) -> Vec<(String, String)> {
        self.branch_prefix_words
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[file, prefix]| (file.clone(), prefix.clone()))
            .collect()
    }

    #[must_use]
    pub fn tag_patterns(&self) -> Vec<(String, String)> {
        self.tag_pattern_words
            .as_chunks::<2>()
            .0
            .iter()
            .map(|[file, pattern]| (file.clone(), pattern.clone()))
            .collect()
    }
}

#[derive(Debug, Args)]
pub struct RecordArgs {
    #[arg(
        required = true,
        help = "Files that hold the JSON release-plz release -o json printed"
    )]
    pub outputs: Vec<PathBuf>,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "OWNER/NAME",
        requires = "verified_commit",
        help = "Repository whose tags to resolve; with --verified-commit"
    )]
    pub repo: Option<String>,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_name = "SHA",
        requires = "repo",
        help = "Full SHA of the commit the release gate verified; also write <package>_commit=<sha> for each released package, the commit its tag is on, and exit 1 before writing anything when a tag is not on that commit itself. Reads GITHUB_TOKEN, which needs contents: read"
    )]
    pub verified_commit: Option<String>,
    #[arg(
        allow_hyphen_values = true,
        long = "release-config",
        value_name = "FILE",
        requires = "verified_commit",
        help = "A release-plz.toml, one per output file; exit 1 when a package it releases to crates.io is already published at its current version, has no git tag in the repository, and is absent from the outputs; needs RUSTUP_TOOLCHAIN and GITHUB_TOKEN"
    )]
    pub release_configs: Vec<PathBuf>,
    #[arg(
        long,
        value_name = "SLUG",
        value_parser = app,
        requires_all = ["verified_commit", "config"],
        help = "Slug of the GitHub App whose bot created the draft releases; with --config, also record each package whose tag for the checked-out version exists, was skipped by release-plz and has exactly one unpublished release, a draft that bot created, so a rerun after a partial failure finalizes it; exit 1 on a draft anyone else created or a second draft"
    )]
    pub app: Option<PlainName>,
    #[arg(
        long,
        value_name = "FILE",
        requires = "app",
        help = "A release-plz.toml of a Cargo root, once per root; gives the tag of each package at the version the checkout holds; needs RUSTUP_TOOLCHAIN"
    )]
    pub config: Vec<PathBuf>,
    #[arg(
        long = "version-groups",
        value_name = "FILE",
        help = "A release-plz.toml, once per Cargo root: packages of one version_group that share the lead's tag are one release, not a duplicate tag"
    )]
    pub version_groups: Vec<PathBuf>,
}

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
        help = "Slug of the release App whose bot account opened and merged the release pull request"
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

#[derive(Debug, Args)]
pub struct PublishArgs {
    #[arg(long, help = "Repository as owner/name")]
    pub repo: String,
    #[arg(long, value_parser = tag, help = "Tag of the draft release")]
    pub tag: PlainName,
    #[arg(
        allow_hyphen_values = true,
        long,
        value_parser = publish_app,
        help = "Slug of the GitHub App whose bot, <slug>[bot], created the draft release"
    )]
    pub app: PlainName,
    #[arg(
        allow_hyphen_values = true,
        long,
        default_value = ".",
        help = "Directory that holds the files and SHA256SUMS"
    )]
    pub dir: PathBuf,
    #[arg(
        long,
        conflicts_with = "files",
        help = "Publish a release that must hold no asset at all; no file or SHA256SUMS is read"
    )]
    pub no_files: bool,
    #[arg(
        long = "optional-asset",
        value_name = "FILE",
        value_parser = file_name,
        conflicts_with = "no_files",
        help = "Exact name of a file to publish besides SHA256SUMS when it is in the directory and to skip, with a notice, when it is not; repeat for each file. A present one is checked and published like a named file, and SHA256SUMS must list it"
    )]
    pub optional_assets: Vec<PlainName>,
    #[arg(
        required_unless_present = "no_files",
        value_delimiter = ',',
        value_parser = file_name,
        help = "Exact names of the files to publish besides SHA256SUMS, separated by commas or repeated; each must be in the directory"
    )]
    pub files: Vec<PlainName>,
}

fn tag(text: &str) -> Result<PlainName, CiError> {
    PlainName::tag(text)
}

fn app(text: &str) -> Result<PlainName, CiError> {
    if SHARED_BOT_SLUGS.contains(&text) {
        return Err(CiError::new(format!(
            "App slug {text:?} is a shared bot that any repository can act as; name the release App of the repository"
        )));
    }
    PlainName::new("App slug", text)
}

fn publish_app(text: &str) -> Result<PlainName, CiError> {
    if text != "github-actions" && SHARED_BOT_SLUGS.contains(&text) {
        return Err(CiError::new(format!(
            "App slug {text:?} is a shared bot that any repository can act as; name the release App of the repository"
        )));
    }
    PlainName::new("App slug", text)
}

fn file_name(text: &str) -> Result<PlainName, CiError> {
    PlainName::new("file", text)
}

#[cfg(test)]
#[path = "cli_release_tests.rs"]
mod tests;
