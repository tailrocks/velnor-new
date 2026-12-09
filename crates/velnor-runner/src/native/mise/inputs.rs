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

#[derive(Debug)]
pub(super) struct MiseInputs {
    pub(super) version: String,
    pub(super) sha256: String,
    pub(super) install_args: String,
    pub(super) binary_only: Option<String>,
}

fn is_false(value: &str) -> bool {
    matches!(value, "false" | "False" | "FALSE")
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
        _ => match BINARY_ONLY_SWITCHES
            .iter()
            .chain([&WORKING_DIRECTORY])
            .find(|name| set.contains_key(**name))
        {
            Some(name) => Err(unsupported(name)),
            None => Ok(None),
        },
    }
}

impl MiseInputs {
    pub(super) fn validate(inputs: &BTreeMap<String, InputValue>) -> Result<Self, ExecError> {
        let mut parsed = Self {
            version: String::new(),
            sha256: String::new(),
            install_args: String::new(),
            binary_only: None,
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
