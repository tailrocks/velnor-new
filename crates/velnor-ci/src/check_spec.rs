// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::num::NonZeroU64;
use std::path::{Component, Path};

use serde::Deserialize;

use crate::error::CiError;
use crate::escape::inert;
use crate::tests_run::runs_nextest;

pub const SPEC_PATH: &str = ".velnor/checks.toml";

const SHELLS_AND_WRAPPERS: &[&str] = &[
    "ash",
    "bash",
    "busybox",
    "cmd",
    "csh",
    "dash",
    "doas",
    "env",
    "eval",
    "fish",
    "ksh",
    "nice",
    "nohup",
    "powershell",
    "pwsh",
    "setsid",
    "sh",
    "su",
    "sudo",
    "tcsh",
    "timeout",
    "xargs",
    "zsh",
];
const CREDENTIAL_ENDINGS: &[&str] = &[
    "ACCESS_KEY",
    "API_KEY",
    "AUTH_CONFIG",
    "CREDENTIALS",
    "PASSPHRASE",
    "PASSWORD",
    "PRIVATE_KEY",
    "SECRET",
    "SECRET_KEY",
    "SIGNING_KEY",
    "TOKEN",
];
const RESERVED_PREFIXES: &[&str] = &["ACTIONS_", "DYLD_", "GIT_CONFIG", "LD_"];
const RESERVED_NAMES: &[&str] = &[
    "BASH_ENV",
    "CARGO_HOME",
    "ENV",
    "GITHUB_ENV",
    "GITHUB_OUTPUT",
    "GITHUB_PATH",
    "GITHUB_STATE",
    "GITHUB_STEP_SUMMARY",
    "HOME",
    "MISE_CARGO_HOME",
    "PATH",
    "TMPDIR",
];

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Document {
    programs: Vec<String>,
    #[serde(rename = "check")]
    checks: Vec<Check>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Check {
    pub name: String,
    pub run: Vec<String>,
    pub dir: Option<String>,
    pub min_tests: Option<NonZeroU64>,
    #[serde(default)]
    pub env: Vec<String>,
}

#[must_use]
pub fn credential_name(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    name == "PAT"
        || name.ends_with("_PAT")
        || CREDENTIAL_ENDINGS
            .iter()
            .any(|ending| name.ends_with(ending))
}

fn passable(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        && !credential_name(name)
        && !RESERVED_NAMES.contains(&name)
        && !RESERVED_PREFIXES
            .iter()
            .any(|prefix| name.starts_with(prefix))
}

fn refuse(name: &str, what: &str) -> CiError {
    CiError::new(format!("{SPEC_PATH}: check {:?} {what}", inert(name)))
}

fn validate(check: &Check, programs: &BTreeSet<&str>) -> Result<(), CiError> {
    let name = check.name.as_str();
    let fail = |what: &str| Err(refuse(name, what));
    let Some(program) = check.run.first() else {
        return fail("has an empty run");
    };
    if program.is_empty() || program.contains(['/', '\\']) {
        return fail("must name its program without a path");
    }
    if SHELLS_AND_WRAPPERS.contains(&program.as_str()) {
        return fail("runs a shell or a command wrapper, which is never allowed");
    }
    if !programs.contains(program.as_str()) {
        return fail("runs a program that `programs` does not list");
    }
    if check.run.iter().any(|argument| argument.contains('\0')) {
        return fail("has a NUL byte in run");
    }
    if let Some(dir) = &check.dir
        && !Path::new(dir)
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir))
    {
        return fail("has a dir that is not a relative path inside the checkout");
    }
    if check.min_tests.is_some() && !runs_nextest(&check.run) {
        return fail("sets min_tests, which needs a `cargo nextest run` command");
    }
    if let Some(refused) = check.env.iter().find(|variable| !passable(variable)) {
        return fail(&format!(
            "asks for the variable {:?}, which a check never gets",
            inert(refused)
        ));
    }
    Ok(())
}

pub fn select(text: &str, names: &[String]) -> Result<Vec<Check>, CiError> {
    let document: Document =
        toml::from_str(text).map_err(|e| CiError::new(format!("{SPEC_PATH} is invalid: {e}")))?;
    let programs: BTreeSet<&str> = document.programs.iter().map(String::as_str).collect();
    let mut declared = BTreeSet::new();
    for check in &document.checks {
        if !declared.insert(check.name.as_str()) {
            return Err(refuse(&check.name, "is declared twice"));
        }
        validate(check, &programs)?;
    }
    names
        .iter()
        .map(|name| {
            document
                .checks
                .iter()
                .find(|check| check.name == *name)
                .cloned()
                .ok_or_else(|| refuse(name, "is not declared at the base commit"))
        })
        .collect()
}
