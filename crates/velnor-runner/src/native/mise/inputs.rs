// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::pin::require_pinned_version;
use crate::exec::{ExecError, InputValue};
use crate::native::mise_lock::is_valid_mise_version;

const CACHE_MUST_BE_FALSE: &str = "jdx/mise-action input 'cache' must be false";
const BINARY_ONLY_SWITCHES: [&str; 4] = ["install", "env", "export_path", "add_shims_to_path"];
const WORKING_DIRECTORY: &str = "working_directory";
const BOOLEAN_INPUTS: [&str; 11] = [
    "auto_update",
    "fetch_from_github",
    "reshim",
    "install",
    "bootstrap",
    "env",
    "wings_enabled",
    "export_path",
    "experimental",
    "add_shims_to_path",
    "monorepo",
];

#[derive(Debug, Clone, Copy)]
pub(super) struct PathSwitches {
    pub(super) env: bool,
    pub(super) export_path: bool,
    pub(super) add_shims_to_path: bool,
}

#[derive(Debug)]
pub(super) struct MiseInputs {
    pub(super) version: String,
    pub(super) sha256: String,
    pub(super) install_args: String,
    pub(super) binary_only: Option<String>,
    pub(super) install: bool,
    pub(super) paths: PathSwitches,
}

fn is_false(value: &str) -> bool {
    value.eq_ignore_ascii_case("false")
}

fn parse_bool(name: &str, value: &str) -> Result<bool, ExecError> {
    match value.to_ascii_lowercase().as_str() {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(ExecError::Invalid(format!(
            "jdx/mise-action input '{name}' must be true or false, got '{value}'"
        ))),
    }
}

fn unsupported(name: &str) -> ExecError {
    ExecError::Unsupported(format!(
        "jdx/mise-action input '{name}' is not supported by velnor-runner"
    ))
}

fn binary_only_mode(
    set: &BTreeMap<String, String>,
    deferred: bool,
) -> Result<Option<String>, ExecError> {
    let switched_off = BINARY_ONLY_SWITCHES
        .iter()
        .all(|name| set.get(*name).is_some_and(|value| is_false(value)));
    match (switched_off, set.get(WORKING_DIRECTORY)) {
        (true, Some(directory)) => Ok(Some(directory.clone())),
        (true, None) if deferred => Ok(Some(String::new())),
        _ if set.contains_key(WORKING_DIRECTORY) => Err(unsupported(WORKING_DIRECTORY)),
        _ => Ok(None),
    }
}

impl MiseInputs {
    pub(super) fn validate(inputs: &BTreeMap<String, InputValue>) -> Result<Self, ExecError> {
        let mut parsed = Self {
            version: String::new(),
            sha256: String::new(),
            install_args: String::new(),
            binary_only: None,
            install: true,
            paths: PathSwitches {
                env: true,
                export_path: true,
                add_shims_to_path: true,
            },
        };
        let mut cache_disabled = false;
        let mut version_known = true;
        let mut binary_only = BTreeMap::new();
        let mut directory_deferred = false;
        for (name, value) in inputs {
            let name = name.to_ascii_lowercase();
            let InputValue::Literal(value) = value else {
                match name.as_str() {
                    "cache" => cache_disabled = true,
                    WORKING_DIRECTORY => directory_deferred = true,
                    "version" => version_known = false,
                    _ => {}
                }
                continue;
            };
            let value = value.trim();
            match name.as_str() {
                "version" => value.clone_into(&mut parsed.version),
                "sha256" => value.clone_into(&mut parsed.sha256),
                "install_args" => value.clone_into(&mut parsed.install_args),
                "cache" if is_false(value) => {
                    cache_disabled = true;
                }
                "cache" => return Err(ExecError::Unsupported(CACHE_MUST_BE_FALSE.to_owned())),
                other if value.is_empty() && BOOLEAN_INPUTS.contains(&other) => {
                    return Err(ExecError::Invalid(format!(
                        "Input does not meet YAML 1.2 \"Core Schema\" specification: {other}\nSupport boolean input list: `true | True | TRUE | false | False | FALSE`"
                    )));
                }
                "cache_save" if value.is_empty() => {}
                "cache_save" => {
                    parse_bool("cache_save", value)?;
                }
                _ if value.is_empty() => {}
                other if BINARY_ONLY_SWITCHES.contains(&other) || other == WORKING_DIRECTORY => {
                    binary_only.insert(other.to_owned(), value.to_owned());
                }
                other => return Err(unsupported(other)),
            }
        }
        if !cache_disabled {
            return Err(ExecError::Unsupported(CACHE_MUST_BE_FALSE.to_owned()));
        }
        for (name, value) in &binary_only {
            match name.as_str() {
                "install" => parsed.install = parse_bool(name, value)?,
                "env" => parsed.paths.env = parse_bool(name, value)?,
                "export_path" => parsed.paths.export_path = parse_bool(name, value)?,
                "add_shims_to_path" => {
                    parsed.paths.add_shims_to_path = parse_bool(name, value)?;
                }
                _ => {}
            }
        }
        parsed.binary_only = binary_only_mode(&binary_only, directory_deferred)?;
        if version_known {
            if !is_valid_mise_version(&parsed.version) {
                return Err(ExecError::Invalid(format!(
                    "mise version '{}' is not an exact YYYY.M.D version",
                    parsed.version
                )));
            }
            require_pinned_version(&parsed.version)?;
        }
        Ok(parsed)
    }
}
