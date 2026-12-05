// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path};

use super::http::{DEFAULT_TIMEOUT, HttpGitHub};
use super::registry::CratesIo;
use crate::cli::{
    CheckConfigArgs, FamilyTagArgs, PreflightArgs, PublishArgs, RecordArgs, VerifyListedArgs,
};
use crate::error::CiError;
use crate::github::Repo;
use crate::publish::{Request, SUMS, publish};
use crate::release::{
    CargoPathEntry, PlainName, check_branch_prefixes, check_cargo_discovery, check_config,
    check_manifests, check_tag_patterns, publishes_to_crates_io, recorded_in_groups, tag_lines,
    version_groups,
};
use crate::release_commit::tagged_commits;
use crate::release_family::{family_tag, lines, require_pushed, tag_of, version_of};
use crate::release_listed::{Listing, listing};
use crate::release_preflight::check_release_source;
use crate::release_published::check_published_tagged;
use crate::release_recover::{DraftListing, recover};
use crate::rulesets::check_tag_rulesets;
use velnor_release::{DEFAULT_RELEASE_APP_SLUG, expected_releases};

const RECOVERY_TOKEN_VARIABLE: &str = "VELNOR_RELEASE_RECOVERY_TOKEN";

pub(super) fn run_preflight(args: &PreflightArgs) -> Result<String, CiError> {
    let github = HttpGitHub::new(super::api_url(), super::token()?, DEFAULT_TIMEOUT);
    check_release_source(
        &github,
        &Repo::parse(&args.repo)?,
        &args.verified_commit,
        &args.branch_prefixes,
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
    let tag = tag_of(&args.tag_pattern, &version_of(&metadata, &args.packages)?)?;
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
            tags.extend(recover(
                &github,
                &drafts,
                listing,
                &repo,
                app,
                &expected_tags(&args.config)?,
                &tags,
            )?);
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

fn recovery_token(app: &PlainName) -> Result<(String, DraftListing), CiError> {
    if app.as_str() == DEFAULT_RELEASE_APP_SLUG {
        return Ok((super::token()?, DraftListing::Partial));
    }
    std::env::var(RECOVERY_TOKEN_VARIABLE)
        .ok()
        .filter(|token| !token.is_empty())
        .map(|token| (token, DraftListing::Complete))
        .ok_or_else(|| {
            CiError::new(format!(
                "set {RECOVERY_TOKEN_VARIABLE} to a token of {app} with push access, because GitHub lists draft releases only for such a caller"
            ))
        })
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

fn expected_tags(configs: &[std::path::PathBuf]) -> Result<BTreeMap<String, String>, CiError> {
    let top = std::env::current_dir()
        .map_err(|e| CiError::new(format!("cannot read the working folder: {e}")))?;
    let mut files = Vec::new();
    for path in configs {
        let text = fs::read_to_string(path)
            .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))?;
        files.push((relative_to(&top, path), text));
    }
    let roots: Vec<String> = configs.iter().map(|path| root_of(&top, path)).collect();
    let known = super::manifests::read(&top, &roots)?;
    let mut tags = BTreeMap::new();
    for release in
        expected_releases(&files, &known.metadata, &known.versions).map_err(CiError::new)?
    {
        if let Some(other) = tags.insert(release.package.clone(), release.tag.clone()) {
            return Err(CiError::new(format!(
                "package {} is released as {other} and as {}",
                release.package, release.tag
            )));
        }
    }
    Ok(tags)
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

fn relative_to(top: &Path, file: &Path) -> String {
    file.strip_prefix(top)
        .unwrap_or(file)
        .components()
        .filter(|part| !matches!(part, Component::CurDir))
        .collect::<std::path::PathBuf>()
        .display()
        .to_string()
}

fn root_of(top: &Path, file: &Path) -> String {
    Path::new(&relative_to(top, file))
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .map_or_else(|| ".".to_owned(), |parent| parent.display().to_string())
}

const CONFIG_ENTRIES: &[(&str, bool)] = &[
    (".cargo", false),
    (".cargo/config", true),
    (".cargo/config.toml", true),
];

fn discovery(top: &Path, file: &Path) -> Result<Vec<CargoPathEntry>, CiError> {
    let relative = file.strip_prefix(top).unwrap_or(file);
    let root = relative.parent().unwrap_or_else(|| Path::new(""));
    if root.is_absolute() || root.components().any(|part| part == Component::ParentDir) {
        return Err(CiError::new(format!(
            "{} is not inside the checkout",
            file.display()
        )));
    }
    let mut entries = Vec::new();
    for directory in root.ancestors() {
        let here = top.join(directory);
        if !directory.as_os_str().is_empty() {
            entries.extend(entry(directory, &here, false)?);
        }
        for &(name, with_text) in CONFIG_ENTRIES {
            entries.extend(entry(&directory.join(name), &here.join(name), with_text)?);
        }
    }
    Ok(entries)
}

fn entry(shown: &Path, real: &Path, with_text: bool) -> Result<Option<CargoPathEntry>, CiError> {
    let fail = |e: std::io::Error| CiError::new(format!("cannot inspect {}: {e}", shown.display()));
    let meta = match fs::symlink_metadata(real) {
        Ok(meta) => meta,
        Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => {
            return Ok(None);
        }
        Err(error) => return Err(fail(error)),
    };
    let symlink = meta.file_type().is_symlink();
    let text = if with_text && meta.is_file() {
        Some(fs::read_to_string(real).map_err(fail)?)
    } else {
        None
    };
    Ok((symlink || text.is_some()).then(|| CargoPathEntry {
        path: shown.display().to_string(),
        symlink,
        text,
    }))
}

pub(super) fn run_publish(args: &PublishArgs) -> Result<String, CiError> {
    let token = super::token()?;
    let repo = Repo::parse(&args.repo)?;
    let mut files = BTreeMap::new();
    let read: &[&str] = if args.no_files { &[] } else { &[SUMS] };
    for name in args
        .files
        .iter()
        .chain(&args.optional_assets)
        .map(PlainName::as_str)
        .chain(read.iter().copied())
    {
        let path = args.dir.join(name);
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
    let status = std::process::Command::new(program)
        .args(rest)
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
