// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use velnor_model::ReleaseRunners;

use crate::bundle::safe_path;
use crate::error::ReleaseError;
use crate::error_asset::AssetProblem;
use crate::family::FamilyPlan;
use crate::plan::BinaryPlan;
use crate::velnor_config::refuse_expressions;

const DEFAULT_ASSET_TIMEOUT_MINUTES: u16 = 60;
pub(crate) const MAX_ASSET_TIMEOUT_MINUTES: u16 = 360;
pub(crate) const MAX_ASSET_RUN_CHARACTERS: usize = 2_000;

const RESERVED_ENV_PREFIXES: &[&str] = &[
    "MISE_", "GITHUB_", "ACTIONS_", "RUNNER_", "VELNOR_", "LD_", "DYLD_", "XDG_", "GIT_",
];
const RESERVED_ENV_KEYS: &[&str] = &[
    "PATH",
    "BASH_ENV",
    "ENV",
    "LD_PRELOAD",
    "DYLD_INSERT_LIBRARIES",
    "NODE_OPTIONS",
    "PERL5OPT",
    "PERL5LIB",
    "TAR_OPTIONS",
    "SHELLOPTS",
    "PS4",
    "HOME",
    "TMPDIR",
];
const FORBIDDEN_SHELL_TOKENS: &[&str] =
    &["&&", "||", "$(", "<(", ">(", "|", "&", ";", "`", "<", ">"];

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct RawAsset {
    pub(crate) name: String,
    pub(crate) file: String,
    pub(crate) runs_on: String,
    pub(crate) run: Vec<String>,
    #[serde(default)]
    pub(crate) tools: Vec<String>,
    #[serde(default)]
    pub(crate) env: BTreeMap<String, String>,
    pub(crate) timeout_minutes: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetPlan {
    pub name: String,
    pub file: String,
    pub runs_on: String,
    pub run: Vec<String>,
    pub tools: Vec<String>,
    pub env: BTreeMap<String, String>,
    pub timeout_minutes: u16,
}

impl AssetPlan {
    #[must_use]
    pub fn file_name(&self) -> &str {
        self.file.rsplit('/').next().unwrap_or(&self.file)
    }
}

fn valid_asset_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_'))
}

fn valid_basename(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with(['.', '-'])
        && !name.ends_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

fn binary_published_files(binaries: &[BinaryPlan]) -> BTreeSet<String> {
    binaries
        .iter()
        .flat_map(|binary| {
            binary
                .platforms
                .iter()
                .flat_map(move |platform| crate::family_assets::published_files(binary, *platform))
        })
        .collect()
}

fn is_windows_runner(runs_on: &str) -> bool {
    let lower = runs_on.to_ascii_lowercase();
    velnor_model::MisePlatform::runner(&lower).is_some_and(|platform| platform.matches("windows"))
        || lower.split(['-', '_', '.']).any(|word| {
            word == "win"
                || word.starts_with("windows")
                || word.strip_prefix("win").is_some_and(|rest| {
                    !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit())
                })
        })
}

fn validate_runner(runs_on: &str, runners: ReleaseRunners) -> Result<(), AssetProblem> {
    if runs_on.trim().is_empty() {
        return Err(AssetProblem::EmptyRunner);
    }
    if !runs_on
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        return Err(AssetProblem::RunnerCharacters(runs_on.to_owned()));
    }
    if runners == ReleaseRunners::Ubuntu2604
        && let Some(refusal) = velnor_model::refused_runner_label(runs_on)
    {
        return Err(AssetProblem::RunnerRefused(refusal));
    }
    if is_windows_runner(runs_on) {
        return Err(AssetProblem::UnsupportedRunnerOs(runs_on.to_owned()));
    }
    Ok(())
}

fn validate_run_command(cmd: &str) -> Result<(), AssetProblem> {
    if cmd.trim().is_empty() {
        return Err(AssetProblem::EmptyCommand);
    }
    if cmd.chars().count() > MAX_ASSET_RUN_CHARACTERS {
        return Err(AssetProblem::RunTooLong);
    }
    if cmd
        .chars()
        .any(|ch| ch.is_control() || matches!(ch, '\u{2028}' | '\u{2029}'))
    {
        return Err(AssetProblem::ControlCharacterInCommand);
    }
    for token in FORBIDDEN_SHELL_TOKENS {
        if cmd.contains(token) {
            return Err(AssetProblem::ForbiddenShellSyntax((*token).to_owned()));
        }
    }
    if cmd.contains("GITHUB_ENV") {
        return Err(AssetProblem::ForbiddenShellSyntax("GITHUB_ENV".to_owned()));
    }
    for word in cmd.split_whitespace() {
        if matches!(word, "if" | "for" | "while" | "case" | "coproc") {
            return Err(AssetProblem::ForbiddenShellSyntax(word.to_owned()));
        }
        let trimmed = word.trim_matches(|ch| matches!(ch, '"' | '\''));
        if trimmed.rsplit('/').next() == Some("mise") {
            return Err(AssetProblem::BareMiseInvocation);
        }
    }
    Ok(())
}

fn validate_tools(tools: &[String]) -> Result<(), AssetProblem> {
    let mut seen = BTreeSet::new();
    for tool in tools {
        let valid = !tool.is_empty()
            && !tool.starts_with('-')
            && tool.bytes().all(|b| {
                b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b':' | b'/' | b'-')
            });
        if !valid {
            return Err(AssetProblem::InvalidTool(tool.clone()));
        }
        if !seen.insert(tool.as_str()) {
            return Err(AssetProblem::DuplicateTool(tool.clone()));
        }
    }
    Ok(())
}

fn validate_env(env: &BTreeMap<String, String>) -> Result<(), AssetProblem> {
    for (key, value) in env {
        let valid_key = !key.is_empty()
            && key
                .bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
            && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !valid_key {
            return Err(AssetProblem::InvalidEnvKey(key.clone()));
        }
        let upper = key.to_ascii_uppercase();
        if RESERVED_ENV_PREFIXES
            .iter()
            .any(|prefix| upper.starts_with(prefix))
            || RESERVED_ENV_KEYS.contains(&upper.as_str())
        {
            return Err(AssetProblem::ReservedEnvKey(key.clone()));
        }
        if value.chars().any(char::is_control) {
            return Err(AssetProblem::ControlCharacterInEnv(key.clone()));
        }
    }
    Ok(())
}

fn matches_version_parts(parts: &[&str], text: &str) -> bool {
    match parts {
        [] => true,
        [only] => text == *only,
        [first, rest @ ..] => {
            let Some(after_first) = text.strip_prefix(first) else {
                return false;
            };
            match rest {
                [last] => after_first
                    .strip_suffix(last)
                    .is_some_and(|mid| !mid.is_empty()),
                _ => (1..after_first.len()).any(|idx| {
                    after_first.is_char_boundary(idx)
                        && matches_version_parts(rest, &after_first[idx..])
                }),
            }
        }
    }
}

fn matches_binary_file(pattern: &str, candidate: &str) -> bool {
    let version = crate::family_assets::VERSION;
    if !pattern.contains(version) {
        return pattern == candidate;
    }
    let parts: Vec<&str> = pattern.split(version).collect();
    matches_version_parts(&parts, candidate)
}

fn validate_asset_file(
    raw_file: &str,
    family: Option<&FamilyPlan>,
    seen_files: &mut BTreeSet<String>,
    binary_files: &BTreeSet<String>,
) -> Result<(), AssetProblem> {
    let basename = raw_file.rsplit('/').next().unwrap_or(raw_file);
    if !safe_path(raw_file) || !valid_basename(basename) {
        return Err(AssetProblem::InvalidFile(raw_file.to_owned()));
    }
    let reserved_checksums = family
        .and_then(|f| f.checksums_file.as_deref())
        .is_some_and(|name| name == basename);
    if matches!(
        basename,
        "SHA256SUMS" | "COMMIT" | "VERSION" | "BINARY-SHA256SUMS"
    ) || reserved_checksums
    {
        return Err(AssetProblem::ReservedFile(basename.to_owned()));
    }
    if !seen_files.insert(basename.to_owned()) {
        return Err(AssetProblem::DuplicateFile(basename.to_owned()));
    }
    if binary_files
        .iter()
        .any(|pattern| matches_binary_file(pattern, basename))
    {
        return Err(AssetProblem::CollidesWithBinary(basename.to_owned()));
    }
    Ok(())
}

fn refuse_asset_expressions(raw: &RawAsset) -> Result<(), ReleaseError> {
    refuse_expressions("assets.name", &[&raw.name])?;
    refuse_expressions("assets.file", &[&raw.file])?;
    refuse_expressions("assets.runs_on", &[&raw.runs_on])?;
    let runs: Vec<&str> = raw.run.iter().map(String::as_str).collect();
    refuse_expressions("assets.run", &runs)?;
    let tools: Vec<&str> = raw.tools.iter().map(String::as_str).collect();
    refuse_expressions("assets.tools", &tools)?;
    let env_values: Vec<&str> = raw
        .env
        .iter()
        .flat_map(|(k, v)| [k.as_str(), v.as_str()])
        .collect();
    refuse_expressions("assets.env", &env_values)?;
    Ok(())
}

pub(crate) fn plan_assets(
    raw: Vec<RawAsset>,
    runners: ReleaseRunners,
    family: Option<&FamilyPlan>,
    binaries: &[BinaryPlan],
) -> Result<Vec<AssetPlan>, ReleaseError> {
    let binary_files = binary_published_files(binaries);
    let mut seen_names = BTreeSet::new();
    let mut seen_files = BTreeSet::new();
    let mut planned = Vec::with_capacity(raw.len());
    for asset in raw {
        let invalid = |problem| ReleaseError::InvalidAsset(asset.name.clone(), problem);
        refuse_asset_expressions(&asset)?;
        if !valid_asset_name(&asset.name) {
            return Err(invalid(AssetProblem::InvalidName));
        }
        if !seen_names.insert(asset.name.clone()) {
            return Err(invalid(AssetProblem::DuplicateName));
        }
        let asset_id = format!("asset-{}", asset.name);
        for binary in binaries {
            for platform in &binary.platforms {
                if format!("{}-{}", binary.package, platform.file_suffix())
                    .eq_ignore_ascii_case(&asset_id)
                {
                    return Err(invalid(AssetProblem::BinaryIdCollision {
                        package: binary.package.clone(),
                        platform: platform.file_suffix().to_owned(),
                    }));
                }
            }
        }
        validate_asset_file(&asset.file, family, &mut seen_files, &binary_files)
            .map_err(invalid)?;
        validate_runner(&asset.runs_on, runners).map_err(invalid)?;
        if asset.run.is_empty() {
            return Err(invalid(AssetProblem::EmptyRunList));
        }
        for cmd in &asset.run {
            validate_run_command(cmd).map_err(invalid)?;
        }
        validate_tools(&asset.tools).map_err(invalid)?;
        validate_env(&asset.env).map_err(invalid)?;
        let timeout_minutes = asset
            .timeout_minutes
            .unwrap_or(DEFAULT_ASSET_TIMEOUT_MINUTES);
        if !(1..=MAX_ASSET_TIMEOUT_MINUTES).contains(&timeout_minutes) {
            return Err(invalid(AssetProblem::TimeoutOutOfRange));
        }
        planned.push(AssetPlan {
            name: asset.name,
            file: asset.file,
            runs_on: asset.runs_on,
            run: asset.run,
            tools: asset.tools,
            env: asset.env,
            timeout_minutes,
        });
    }
    Ok(planned)
}
