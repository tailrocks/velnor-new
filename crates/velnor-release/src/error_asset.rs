// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::asset::{MAX_ASSET_RUN_CHARACTERS, MAX_ASSET_TIMEOUT_MINUTES};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AssetProblem {
    InvalidName,
    DuplicateName,
    InvalidFile(String),
    ReservedFile(String),
    DuplicateFile(String),
    CollidesWithBinary(String),
    BinaryIdCollision { package: String, platform: String },
    EmptyRunner,
    RunnerCharacters(String),
    RunnerRefused(String),
    UnsupportedRunnerOs(String),
    EmptyRunList,
    EmptyCommand,
    RunTooLong,
    ControlCharacterInCommand,
    ForbiddenShellSyntax(String),
    BareMiseInvocation,
    InvalidTool(String),
    DuplicateTool(String),
    InvalidEnvKey(String),
    ReservedEnvKey(String),
    ControlCharacterInEnv(String),
    TimeoutOutOfRange,
}

impl fmt::Display for AssetProblem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidName => write!(
                f,
                "must have a name of 1..=64 lowercase ASCII letters, digits, '-' or '_' starting with a letter or digit"
            ),
            Self::DuplicateName => write!(f, "is declared more than once in [[assets]]"),
            Self::InvalidFile(path) => write!(
                f,
                "names file {path:?}, which must be a safe relative path whose file name uses letters, digits, '.', '_' and '-' without leading '.' or '-' or trailing '.'"
            ),
            Self::ReservedFile(name) => write!(
                f,
                "publishes file {name:?}, which is reserved for release metadata or checksums"
            ),
            Self::DuplicateFile(name) => write!(
                f,
                "publishes file {name:?}, which another [[assets]] entry already publishes"
            ),
            Self::CollidesWithBinary(name) => write!(
                f,
                "publishes file {name:?}, which collides with a [[binaries]] release asset"
            ),
            Self::BinaryIdCollision { package, platform } => write!(
                f,
                "collides with the job or artifact id of [[binaries]] package {package:?} on platform {platform:?}"
            ),
            Self::EmptyRunner => write!(f, "must specify a non-empty runs_on label"),
            Self::RunnerCharacters(runner) => write!(
                f,
                "uses runs_on {runner:?}, which may only contain ASCII letters, digits, '-', '_' and '.'"
            ),
            Self::RunnerRefused(reason) => write!(f, "{reason}"),
            Self::UnsupportedRunnerOs(runner) => write!(
                f,
                "uses Windows runner {runner:?}, which [[assets]] does not support; use a Linux or macOS runner"
            ),
            Self::EmptyRunList => write!(f, "must list at least one command in run"),
            Self::EmptyCommand => write!(f, "contains an empty command in run"),
            Self::RunTooLong => write!(
                f,
                "contains a run command longer than {MAX_ASSET_RUN_CHARACTERS} characters"
            ),
            Self::ControlCharacterInCommand => write!(f, "contains a control character in run"),
            Self::ForbiddenShellSyntax(token) => write!(
                f,
                "contains forbidden shell syntax {token:?} in run; list each command as a separate array entry instead"
            ),
            Self::BareMiseInvocation => write!(
                f,
                "invokes bare mise in run; declare tools = [...] instead so the generated job installs and runs them in isolation"
            ),
            Self::InvalidTool(tool) => write!(
                f,
                "names tool {tool:?}, which must be an unversioned mise tool key (no '@version' or leading '-')"
            ),
            Self::DuplicateTool(tool) => write!(f, "lists tool {tool:?} more than once in tools"),
            Self::InvalidEnvKey(key) => write!(
                f,
                "sets env key {key:?}, which must be a valid POSIX identifier"
            ),
            Self::ReservedEnvKey(key) => write!(
                f,
                "sets reserved env key {key:?}, which cannot be overridden on an asset build job"
            ),
            Self::ControlCharacterInEnv(key) => {
                write!(f, "contains a control character in env value for {key:?}")
            }
            Self::TimeoutOutOfRange => write!(
                f,
                "has timeout_minutes outside 1..={MAX_ASSET_TIMEOUT_MINUTES}"
            ),
        }
    }
}
