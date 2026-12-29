// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path};

use super::cargo_discovery::discovery;
use super::http::{DEFAULT_TIMEOUT, HttpGitHub};
use super::registry::CratesIo;
use super::release_recovery::{expected, recovery_token};
use crate::cli::{
    CheckConfigArgs, FamilyTagArgs, PreflightArgs, PublishArgs, RecordArgs, ReleaseCommand,
    VerifyListedArgs,
};
use crate::error::CiError;
use crate::github::Repo;
use crate::publish::{Request, SUMS, publish};
use crate::release::{
    PlainName, check_branch_prefixes, check_cargo_discovery, check_config, check_manifests,
    check_tag_patterns, publishes_to_crates_io, recorded_in_groups, tag_lines, version_groups,
};
use crate::release_commit::tagged_commits;
use crate::release_family::{
    family_tag, homebrew_version_of, lines, require_pushed, tag_of, version_of,
};
use crate::release_listed::{Listing, listing};
use crate::release_preflight::check_release_source;
use crate::release_published::check_published_tagged;
use crate::release_recover::Recovery;
use crate::rulesets::check_tag_rulesets;
use velnor_release::homebrew::{TagForm, Version, expand_asset_template};
use velnor_release::{TapError, expected_releases, valid_linux_x64_archive};

const TAP_LINUX_X64_ASSETS_ENV: &str = "VELNOR_TAP_LINUX_X64_ASSETS";

pub(super) fn run(command: ReleaseCommand) -> Result<String, CiError> {
    match command {
        ReleaseCommand::Record(args) => run_record(&args),
        ReleaseCommand::Preflight(args) => run_preflight(&args),
        ReleaseCommand::Publish(args) => run_publish(&args),
        ReleaseCommand::FamilyTag(args) => run_family_tag(&args),
        ReleaseCommand::CheckConfig(args) => run_check_config(&args),
        ReleaseCommand::Align(args) => super::release_align::run_align(&args),
        ReleaseCommand::VerifyListed(args) => run_verify_listed(&args),
        ReleaseCommand::CheckMacho(args) => super::release_macho::run_check_macho(&args),
        ReleaseCommand::PreviewVersion(args) => super::release_preview::run_preview_version(&args),
        ReleaseCommand::PreviewStatus(args) => super::release_preview::run_preview_status(&args),
        ReleaseCommand::PreviewTag(args) => super::release_preview::run_preview_tag(&args),
        ReleaseCommand::PrunePreviews(args) => super::release_preview::run_prune_previews(&args),
    }
}

pub(super) fn run_preflight(args: &PreflightArgs) -> Result<String, CiError> {
    let github = HttpGitHub::new(super::api_url(), super::token()?, DEFAULT_TIMEOUT);
    check_release_source(
        &github,
        &Repo::parse(&args.repo)?,
        &args.verified_commit,
        &args.branch_prefixes,
        args.app.as_str(),
    )?;
    Ok(format!(
        "release-plz would tag the verified commit {}\n",
        args.verified_commit
    ))
}

pub(super) fn run_family_tag(args: &FamilyTagArgs) -> Result<String, CiError> {
    let metadata = args
        .metadata
        .iter()
        .map(|path| {
            fs::read_to_string(path)
                .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))
        })
        .collect::<Result<Vec<_>, CiError>>()?;
    let version = if args.require_stable_version {
        let parsed = homebrew_version_of(&metadata, &args.packages)?;
        let form = stable_homebrew_tag_form(&args.tag_pattern)?;
        if !args.tap_casks_only {
            check_tap_linux_x64_assets(&parsed, &form)?;
        }
        parsed.to_string()
    } else {
        version_of(&metadata, &args.packages)?
    };
    let tag = tag_of(&args.tag_pattern, &version)?;
    if let Some(pushed) = &args.pushed_tag {
        require_pushed(&tag, pushed)?;
    }
    let github = HttpGitHub::new(super::api_url(), super::token()?, DEFAULT_TIMEOUT);
    let outcome = family_tag(
        &github,
        &Repo::parse(&args.repo)?,
        &args.verified_commit,
        &tag,
    )?;
    let text = lines(&outcome);
    super::append_outputs(&text)?;
    Ok(text)
}

fn stable_homebrew_tag_form(pattern: &str) -> Result<TagForm, CiError> {
    match TagForm::parse(pattern) {
        Some(form @ (TagForm::V | TagForm::Bare | TagForm::Prefixed { .. })) => Ok(form),
        _ => Err(CiError::new(
            TapError::InvalidFamilyTag {
                value: pattern.to_owned(),
            }
            .to_string(),
        )),
    }
}

fn check_tap_linux_x64_assets(version: &Version, tag_form: &TagForm) -> Result<(), CiError> {
    let raw = std::env::var(TAP_LINUX_X64_ASSETS_ENV).map_err(|_| {
        CiError::new(format!(
            "{TAP_LINUX_X64_ASSETS_ENV} is required when --require-stable-version is set"
        ))
    })?;
    let pairs: Vec<(String, String)> = serde_json::from_str(&raw)
        .map_err(|e| CiError::new(format!("{TAP_LINUX_X64_ASSETS_ENV} is not valid JSON: {e}")))?;
    if pairs.is_empty() {
        return Err(CiError::new(format!(
            "{TAP_LINUX_X64_ASSETS_ENV} must list at least one formula"
        )));
    }
    for (formula, template) in pairs {
        let asset = expand_asset_template(&template, version);
        if !valid_linux_x64_archive(&asset, tag_form) {
            return Err(CiError::new(
                TapError::InvalidAssetName {
                    value: formula,
                    asset,
                }
                .to_string(),
            ));
        }
    }
    Ok(())
}

pub(super) fn run_record(args: &RecordArgs) -> Result<String, CiError> {
    let outputs = args
        .outputs
        .iter()
        .map(|path| {
            fs::read_to_string(path)
                .map(|text| (path.display().to_string(), text))
                .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))
        })
        .collect::<Result<Vec<_>, CiError>>()?;
    let mut tags = recorded_in_groups(&outputs, &read_version_groups(&args.version_groups)?)?;
    let mut lines = String::new();
    if let (Some(repo), Some(verified)) = (&args.repo, &args.verified_commit) {
        let github = HttpGitHub::new(super::api_url(), super::token()?, DEFAULT_TIMEOUT);
        let repo = Repo::parse(repo)?;
        if let Some(app) = &args.app {
            let (token, listing) = recovery_token(app)?;
            let drafts = HttpGitHub::new(super::api_url(), token, DEFAULT_TIMEOUT);
            let recovery = Recovery {
                github: &github,
                drafts: &drafts,
                listing,
                repo: &repo,
                app,
                verified,
            };
            tags.extend(recovery.recover(&expected(&args.config)?, &tags)?);
        }
        lines.push_str(&tag_lines(&tags));
        lines.push_str(&tagged_commits(&github, &repo, verified, &tags)?);
    } else {
        lines.push_str(&tag_lines(&tags));
    }
    if !args.release_configs.is_empty() {
        check_published(args, &outputs, &tags)?;
    }
    super::append_outputs(&lines)?;
    Ok(lines)
}

fn read_version_groups(
    configs: &[std::path::PathBuf],
) -> Result<BTreeMap<String, String>, CiError> {
    let top = std::env::current_dir()
        .map_err(|e| CiError::new(format!("cannot read the working folder: {e}")))?;
    let files = configs
        .iter()
        .map(|path| {
            fs::read_to_string(path)
                .map(|text| (root_of(&top, path), text))
                .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))
        })
        .collect::<Result<Vec<_>, CiError>>()?;
    version_groups(&files)
}

fn check_published(
    args: &RecordArgs,
    outputs: &[(String, String)],
    tags: &BTreeMap<PlainName, PlainName>,
) -> Result<(), CiError> {
    let (Some(repo), true) = (&args.repo, args.release_configs.len() == outputs.len()) else {
        return Err(CiError::new(
            "--release-config needs --repo and one release-plz.toml for each output file",
        ));
    };
    let top = std::env::current_dir()
        .map_err(|e| CiError::new(format!("cannot read the working folder: {e}")))?;
    let files = args
        .release_configs
        .iter()
        .map(|path| {
            fs::read_to_string(path)
                .map(|text| (relative_to(&top, path), text))
                .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))
        })
        .collect::<Result<Vec<_>, CiError>>()?;
    let roots: Vec<String> = args
        .release_configs
        .iter()
        .map(|path| root_of(&top, path))
        .collect();
    let known = super::manifests::read(&top, &roots)?;
    let expected =
        expected_releases(&files, &known.metadata, &known.versions).map_err(CiError::new)?;
    let github = HttpGitHub::new(super::api_url(), super::token()?, DEFAULT_TIMEOUT);
    check_published_tagged(
        &github,
        &Repo::parse(repo)?,
        &CratesIo::new(),
        &expected,
        tags,
    )
}

pub(super) fn run_check_config(args: &CheckConfigArgs) -> Result<String, CiError> {
    let files = args
        .files
        .iter()
        .map(|path| {
            fs::read_to_string(path)
                .map(|text| (path.display().to_string(), text))
                .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))
        })
        .collect::<Result<Vec<_>, CiError>>()?;
    let top = std::env::current_dir()
        .map_err(|e| CiError::new(format!("cannot read the working folder: {e}")))?;
    let mut discovered = Vec::new();
    for path in &args.files {
        let entries = discovery(&top, path)?;
        check_cargo_discovery(&entries, false)?;
        discovered.push(entries);
    }
    let output = check_config(&files)?;
    let known = if args.manifests {
        let roots: Vec<String> = args.files.iter().map(|path| root_of(&top, path)).collect();
        let known = super::manifests::read(&top, &roots)?;
        let relative: Vec<(String, String)> = args
            .files
            .iter()
            .zip(&files)
            .map(|(path, (_, text))| (relative_to(&top, path), text.clone()))
            .collect();
        check_manifests(
            &relative,
            &known.metadata,
            &known.manifests,
            args.released_versions.then_some(&known.versions),
        )?;
        Some(known)
    } else {
        None
    };
    let metadata = known.as_ref().map(|known| &known.metadata);
    for ((path, (_, text)), entries) in args.files.iter().zip(&files).zip(&discovered) {
        let publishes = publishes_to_crates_io(&root_of(&top, path), text, metadata)?;
        check_cargo_discovery(entries, publishes)?;
    }
    check_branch_prefixes(&files, &args.branch_prefixes())?;
    let patterns = args.tag_patterns();
    check_tag_patterns(&files, &patterns)?;
    if let Some(repo) = &args.repo {
        check_tag_rulesets(
            &HttpGitHub::new(super::api_url(), super::token()?, DEFAULT_TIMEOUT),
            &Repo::parse(repo)?,
            &patterns,
        )?;
    }
    Ok(output)
}

pub(super) fn relative_to(top: &Path, file: &Path) -> String {
    file.strip_prefix(top)
        .unwrap_or(file)
        .components()
        .filter(|part| !matches!(part, Component::CurDir))
        .collect::<std::path::PathBuf>()
        .display()
        .to_string()
}

pub(super) fn root_of(top: &Path, file: &Path) -> String {
    Path::new(&relative_to(top, file))
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| ".".to_owned(), |parent| parent.display().to_string())
}

pub(super) fn run_publish(args: &PublishArgs) -> Result<String, CiError> {
    crate::publish::check_publish_app(&args.tag, &args.app)?;
    let token = super::token()?;
    let repo = Repo::parse(&args.repo)?;
    let files = publish_files(args)?;
    let request = Request {
        tag: args.tag.clone(),
        app: args.app.clone(),
        names: args.files.clone(),
        optional: args.optional_assets.clone(),
        files,
        assetless: args.no_files,
    };
    publish(
        &HttpGitHub::new(super::api_url(), token, DEFAULT_TIMEOUT),
        &repo,
        &request,
    )
}

fn publish_files(args: &PublishArgs) -> Result<BTreeMap<String, Vec<u8>>, CiError> {
    if args.no_files {
        return Ok(BTreeMap::new());
    }
    let directory = fs::canonicalize(&args.dir).map_err(|error| {
        CiError::new(format!(
            "cannot resolve release directory {}: {error}",
            args.dir.display()
        ))
    })?;
    let mut files = BTreeMap::new();
    for name in args
        .files
        .iter()
        .chain(&args.optional_assets)
        .map(PlainName::as_str)
        .chain([SUMS])
    {
        let path = directory.join(name);
        match fs::read(&path) {
            Ok(bytes) => {
                files.insert(name.to_owned(), bytes);
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => {
                return Err(CiError::new(format!(
                    "cannot read {}: {error}",
                    path.display()
                )));
            }
        }
    }
    Ok(files)
}

pub(super) fn run_verify_listed(args: &VerifyListedArgs) -> Result<String, CiError> {
    let sums = fs::read(args.dir.join(SUMS))
        .map_err(|error| CiError::new(format!("cannot read {SUMS}: {error}")))?;
    let name = args.file.as_str();
    let present = args
        .dir
        .join(name)
        .try_exists()
        .map_err(|error| CiError::new(format!("cannot read {name}: {error}")))?;
    if listing(&sums, name, present)? == Listing::Unlisted {
        return Ok(format!(
            "skipped optional {name}: {SUMS} does not list it\n"
        ));
    }
    let (program, rest) = args
        .command
        .split_first()
        .ok_or_else(|| CiError::new("name a command to run"))?;
    let mut command = std::process::Command::new(program);
    command.args(rest);
    crate::cargo_run::leave_cargo_run(&mut command);
    let status = command
        .status()
        .map_err(|error| CiError::new(format!("cannot run {program}: {error}")))?;
    if status.success() {
        Ok(format!("verified optional {name}\n"))
    } else {
        Err(CiError::new(format!(
            "{program} failed for {name}: {status}"
        )))
    }
}
