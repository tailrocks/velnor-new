// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use crate::exec::{ExecError, InputValue, Inputs};

const INPUTS: [&str; 4] = [
    "version",
    "sha256-linux-x64",
    "sha256-linux-arm64",
    "sha256-macos-arm64",
];
pub(super) const MAX_BYTES: u64 = 268_435_456;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Platform {
    pub(super) name: &'static str,
    pub(super) triple: &'static str,
    pub(super) input: &'static str,
}

pub(super) fn platform(runner_os: &str, runner_arch: &str) -> Option<Platform> {
    match (runner_os, runner_arch) {
        ("Linux", "X64") => Some(Platform {
            name: "linux-x64",
            triple: "x86_64-unknown-linux-musl",
            input: "sha256-linux-x64",
        }),
        ("Linux", "ARM64") => Some(Platform {
            name: "linux-arm64",
            triple: "aarch64-unknown-linux-musl",
            input: "sha256-linux-arm64",
        }),
        ("macOS", "ARM64") => Some(Platform {
            name: "macos-arm64",
            triple: "aarch64-apple-darwin",
            input: "sha256-macos-arm64",
        }),
        _ => None,
    }
}

pub(super) fn require_inputs(inputs: &BTreeMap<String, InputValue>) -> Result<(), ExecError> {
    if let Some(name) = inputs
        .keys()
        .find(|name| !INPUTS.contains(&name.to_ascii_lowercase().as_str()))
    {
        return Err(ExecError::Unsupported(format!(
            "setup-velnor input '{name}' is not supported by velnor-runner"
        )));
    }
    if !inputs
        .keys()
        .any(|name| name.eq_ignore_ascii_case("version"))
    {
        return Err(ExecError::Invalid(
            "setup-velnor input 'version' is required".to_owned(),
        ));
    }
    Ok(())
}

pub(super) fn is_version(text: &str) -> bool {
    let parts: Vec<&str> = text.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

pub(super) fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub(super) struct Resolved {
    pub(super) version: String,
    pub(super) archive: String,
    pub(super) expected: String,
}

fn nonempty<'a>(env: &'a BTreeMap<String, String>, name: &str) -> Option<&'a str> {
    env.get(name)
        .map(String::as_str)
        .filter(|value| !value.is_empty())
}

pub(super) fn resolve(inputs: &Inputs, env: &BTreeMap<String, String>) -> Result<Resolved, String> {
    let os = nonempty(env, "RUNNER_OS").unwrap_or_default();
    let arch = nonempty(env, "RUNNER_ARCH").unwrap_or_default();
    if nonempty(env, "RUNNER_TEMP").is_none() {
        return Err("RUNNER_TEMP must be set".to_owned());
    }
    let version = inputs.get("version").cloned().unwrap_or_default();
    if !is_version(&version) {
        return Err(format!(
            "version '{version}' must be MAJOR.MINOR.PATCH, digits only"
        ));
    }
    let platform =
        platform(os, arch).ok_or_else(|| format!("velnor-ci has no build for {os} {arch}"))?;
    let expected = inputs.get(platform.input).cloned().unwrap_or_default();
    if expected.is_empty() {
        return Err(format!("no SHA-256 was given for {}", platform.name));
    }
    if !is_digest(&expected) {
        return Err(format!(
            "the SHA-256 for {} is not 64 lowercase hex digits",
            platform.name
        ));
    }
    let archive = format!("velnor-ci-{}.tar.gz", platform.triple);
    Ok(Resolved {
        version,
        archive,
        expected,
    })
}
