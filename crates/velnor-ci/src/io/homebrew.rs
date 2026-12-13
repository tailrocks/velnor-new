// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod candidate;
mod check_detected;
mod dispatch;
mod homebrew_verify;
mod propose;
mod snapshot;
mod source;
mod stage;
mod verifier;

use std::ffi::OsStr;
use std::fmt::Write;
use std::fs;
use std::io::ErrorKind;
use std::path::Path;
use std::process::Command;

use velnor_model::HOMEBREW_CONFIG_PATH;
use velnor_release::homebrew::{Existing, MAX_FORMULA_BYTES};
use velnor_release::{FormulaConfig, HomebrewConfig, TapRepo, parse_config};

use self::candidate::{Candidate, resolve};
use self::source::GitHubTapSource;
use self::verifier::GhVerifier;
use super::http::{DEFAULT_TIMEOUT, HttpGitHub, trusted_api};
use super::{api_url, append_outputs, current_dir, open_regular, read_limited, token};
use crate::cli::{HomebrewCommand, UpdateArgs};
use crate::error::CiError;
use crate::homebrew::{Limits, Outcome, UpdateError, UpdateMode, update_formula};
use crate::homebrew_verify::check_case_collisions;

const REPOSITORY_VARIABLE: &str = "GITHUB_REPOSITORY";
const GH_VERSION_VARIABLE: &str = "VELNOR_GH_VERSION";
const FORMULA_DIRECTORY: &str = "Formula";
const ALIAS_DIRECTORY: &str = "aliases";
const CONFIG_LIMIT: u64 = 1 << 20;

const ALLOWED_SUBPROCESS_VARS: &[&str] = &[
    "PATH",
    "HOME",
    "USER",
    "LOGNAME",
    "TMPDIR",
    "TEMP",
    "TMP",
    "RUNNER_TEMP",
    "LANG",
    "TZ",
    "TERM",
    "MISE_DATA_DIR",
    "MISE_CACHE_DIR",
    "MISE_STATE_DIR",
    "MISE_CONFIG_DIR",
    "MISE_GLOBAL_CONFIG_FILE",
    "MISE_TRUSTED_CONFIG_PATHS",
    "__MISE_ACTIVE_WRAPPERS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "ALL_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "all_proxy",
    "no_proxy",
    "HOMEBREW_NO_AUTO_UPDATE",
    "HOMEBREW_NO_ANALYTICS",
];

const ALLOWED_SUBPROCESS_PREFIXES: &[&str] = &["LC_", "XDG_", "SSL_CERT_"];

pub(super) fn scrubbed_command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    command.env_clear();
    for (name, value) in std::env::vars_os() {
        let keep = name.to_str().is_some_and(|key| {
            ALLOWED_SUBPROCESS_VARS.contains(&key)
                || ALLOWED_SUBPROCESS_PREFIXES
                    .iter()
                    .any(|prefix| key.starts_with(prefix))
        });
        if keep {
            command.env(name, value);
        }
    }
    command
}

pub(super) fn scrubbed_git() -> Command {
    let mut command = scrubbed_command("git");
    command
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_TERMINAL_PROMPT", "0");
    command
}

pub(super) fn run(command: HomebrewCommand) -> Result<String, CiError> {
    match command {
        HomebrewCommand::Update(args) => update(&args),
        HomebrewCommand::Verify(args) => homebrew_verify::verify(&args),
        HomebrewCommand::CheckDetectedVersions(args) => check_detected::check(&args),
        HomebrewCommand::Propose(args) => propose::run_propose(&args),
        HomebrewCommand::Dispatch(args) => dispatch::run_dispatch(&args),
    }
}

fn nonempty(value: Option<&String>) -> Option<&str> {
    value.map(String::as_str).filter(|text| !text.is_empty())
}

fn read_beneath(root: &Path, components: &[&str], limit: u64) -> Result<Option<String>, CiError> {
    let Some((last, parents)) = components.split_last() else {
        return Ok(None);
    };
    let mut path = root.to_path_buf();
    for component in parents {
        path.push(component);
        match fs::symlink_metadata(&path) {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(CiError::new(format!("cannot read {}: {e}", path.display()))),
            Ok(meta) if meta.file_type().is_symlink() || !meta.is_dir() => {
                return Err(CiError::new(format!(
                    "{} is not a plain directory",
                    path.display()
                )));
            }
            Ok(_) => {}
        }
    }
    path.push(last);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(CiError::new(format!("cannot read {}: {e}", path.display()))),
        Ok(_) => {}
    }
    let file = open_regular(&path)
        .ok_or_else(|| CiError::new(format!("{} is not a regular file", path.display())))?;
    let bytes = read_limited(file, limit)
        .map_err(|e| CiError::new(format!("cannot read {}: {e}", path.display())))?;
    String::from_utf8(bytes)
        .map(Some)
        .map_err(|_| CiError::new(format!("{} is not UTF-8", path.display())))
}

fn read_config(checkout: &Path) -> Result<HomebrewConfig, CiError> {
    let config = HOMEBREW_CONFIG_PATH;
    let components: Vec<&str> = config.as_str().split('/').collect();
    let text = read_beneath(checkout, &components, CONFIG_LIMIT)?
        .ok_or_else(|| CiError::new(format!("{HOMEBREW_CONFIG_PATH} does not exist")))?;
    parse_config(&text).map_err(|e| CiError::new(e.to_string()))
}

fn collect_paths(directory: &Path, prefix: &str, paths: &mut Vec<String>) -> Result<(), CiError> {
    let entries = fs::read_dir(directory)
        .map_err(|error| CiError::new(format!("cannot read {}: {error}", directory.display())))?;
    for entry in entries {
        let entry = entry.map_err(|error| {
            CiError::new(format!("cannot read {}: {error}", directory.display()))
        })?;
        let path = entry.path();
        let name = entry
            .file_name()
            .into_string()
            .map_err(|_| CiError::new(format!("{} has a non-UTF-8 path", path.display())))?;
        let relative = if prefix.is_empty() {
            name
        } else {
            format!("{prefix}/{name}")
        };
        let file_type = entry
            .file_type()
            .map_err(|error| CiError::new(format!("cannot read {}: {error}", path.display())))?;
        paths.push(relative.clone());
        if file_type.is_dir() {
            collect_paths(&path, &relative, paths)?;
        }
    }
    Ok(())
}

fn managed_paths(root: &Path) -> Result<Vec<String>, CiError> {
    let metadata = fs::symlink_metadata(root)
        .map_err(|error| CiError::new(format!("cannot read {}: {error}", root.display())))?;
    if metadata.file_type().is_symlink() || !metadata.is_dir() {
        return Err(CiError::new(format!(
            "{} is not a plain directory",
            root.display()
        )));
    }
    let mut paths = Vec::new();
    let entries = fs::read_dir(root)
        .map_err(|error| CiError::new(format!("cannot read {}: {error}", root.display())))?;
    for entry in entries {
        let entry = entry
            .map_err(|error| CiError::new(format!("cannot read {}: {error}", root.display())))?;
        let file_name = entry.file_name();
        let encoded_name = file_name.as_encoded_bytes();
        if encoded_name.eq_ignore_ascii_case(FORMULA_DIRECTORY.as_bytes())
            || encoded_name.eq_ignore_ascii_case(ALIAS_DIRECTORY.as_bytes())
        {
            let name = file_name.into_string().map_err(|_| {
                CiError::new(format!("{} has a non-UTF-8 path", entry.path().display()))
            })?;
            let path = entry.path();
            let file_type = entry.file_type().map_err(|error| {
                CiError::new(format!("cannot read {}: {error}", path.display()))
            })?;
            paths.push(name.clone());
            if file_type.is_dir() {
                collect_paths(&path, &name, &mut paths)?;
            }
        }
    }
    Ok(paths)
}

fn existing(checkout: &Path, formula: &FormulaConfig) -> Result<Existing, UpdateError> {
    let file = format!("{}.rb", formula.name);
    match read_beneath(
        checkout,
        &[FORMULA_DIRECTORY, &file],
        MAX_FORMULA_BYTES as u64,
    )? {
        None => Ok(Existing::Absent),
        Some(text) => Ok(Existing::classify(&text, formula)?),
    }
}

struct Environment {
    tap: TapRepo,
    token: String,
    api: String,
    gh_version: String,
}

fn environment() -> Result<Environment, CiError> {
    let token = token()?;
    let repository = std::env::var(REPOSITORY_VARIABLE)
        .map_err(|_| CiError::new(format!("set {REPOSITORY_VARIABLE} to the tap repository")))?;
    let tap = TapRepo::parse(&repository).ok_or_else(|| {
        CiError::new("this repository is not a tap: its name must start with homebrew-")
    })?;
    let api = api_url();
    if !trusted_api(&api) {
        return Err(CiError::new(
            "GITHUB_API_URL must use HTTPS or loopback HTTP",
        ));
    }
    let gh_version = std::env::var(GH_VERSION_VARIABLE)
        .ok()
        .filter(|version| !version.is_empty())
        .ok_or_else(|| {
            CiError::new(format!(
                "set {GH_VERSION_VARIABLE} to the pinned gh version"
            ))
        })?;
    Ok(Environment {
        tap,
        token,
        api,
        gh_version,
    })
}

fn select<'a>(
    config: &'a HomebrewConfig,
    name: Option<&str>,
) -> Result<Vec<&'a FormulaConfig>, CiError> {
    let Some(name) = name else {
        return Ok(config.formulas.iter().collect());
    };
    config
        .formulas
        .iter()
        .find(|formula| formula.name.as_str() == name)
        .map(|formula| vec![formula])
        .ok_or_else(|| {
            CiError::new(format!(
                "formula {name} is not listed in {HOMEBREW_CONFIG_PATH}"
            ))
        })
}

fn update(args: &UpdateArgs) -> Result<String, CiError> {
    let name = nonempty(args.formula.as_ref());
    let tag = nonempty(args.tag.as_ref());
    if tag.is_some() && name.is_none() {
        return Err(CiError::new("--tag needs --formula"));
    }
    let checkout = current_dir()?;
    let paths = managed_paths(&checkout)?;
    check_case_collisions(paths.iter().map(String::as_str))
        .map_err(|error| CiError::new(error.to_string()))?;
    let config = read_config(&checkout)?;
    let formulas = select(&config, name)?;
    let environment = environment()?;
    let requested = args
        .candidate_dir
        .as_deref()
        .filter(|path| !path.as_os_str().is_empty());
    let candidate = resolve(requested, &checkout)?;
    let source = GitHubTapSource::new(HttpGitHub::new(
        environment.api.clone(),
        environment.token.clone(),
        DEFAULT_TIMEOUT,
    ));
    let verifier = GhVerifier::new(environment.gh_version.clone(), environment.token.clone());
    let mode = tag.map_or(UpdateMode::Schedule, UpdateMode::Dispatch);
    let mut report = String::new();
    let mut failures = Vec::new();
    let mut changed = false;
    for formula in formulas {
        let outcome = existing(&checkout, formula).and_then(|existing| {
            update_formula(
                formula,
                &environment.tap,
                mode,
                &existing,
                &source,
                &verifier,
                &Limits::RELEASE,
            )
        });
        match outcome.and_then(|done| publish(&candidate, formula, done, &mut report)) {
            Ok(wrote) => changed |= wrote,
            Err(error) => failures.push(format!("{}: {error}", formula.name)),
        }
    }
    append_outputs(&format!("any_changed={changed}\n"))?;
    print!("{report}");
    if failures.is_empty() {
        Ok(String::new())
    } else {
        Err(CiError::new(failures.join("\n")))
    }
}

fn publish(
    candidate: &Candidate,
    formula: &FormulaConfig,
    done: crate::homebrew::UpdateReport,
    report: &mut String,
) -> Result<bool, UpdateError> {
    let name = &formula.name;
    for skip in &done.skips {
        let _ = writeln!(report, "{skip}");
    }
    match done.outcome {
        Outcome::Updated(updated) => {
            candidate.write(name.as_str(), &updated.text)?;
            let _ = writeln!(report, "{name}: {}", updated.version);
            Ok(true)
        }
        Outcome::Unchanged => {
            let _ = writeln!(report, "{name}: unchanged");
            Ok(false)
        }
        Outcome::NoMatchingRelease => {
            let _ = writeln!(
                report,
                "{name}: no release of {} matches its tag form",
                formula.source
            );
            Ok(false)
        }
        Outcome::SkippedMissingAsset { tag, asset } => {
            let _ = writeln!(report, "skip {name} {tag}: missing {asset}");
            Ok(false)
        }
        Outcome::Skipped => Ok(false),
    }
}
