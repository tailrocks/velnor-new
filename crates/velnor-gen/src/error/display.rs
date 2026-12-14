// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::{self, Display};

use velnor_model::HelperVersion;
use velnor_render::RuleViolation;

pub(super) fn fmt_rules(f: &mut fmt::Formatter<'_>, violations: &[RuleViolation]) -> fmt::Result {
    f.write_str("the generated workflow breaks the YAML rules:")?;
    for violation in violations {
        write!(f, "\n  {violation}")?;
    }
    Ok(())
}

pub(super) fn fmt_homebrew_floor(
    f: &mut fmt::Formatter<'_>,
    version: &HelperVersion,
) -> fmt::Result {
    write!(
        f,
        // helper-gate: first in tools-v0.1.132 via 2ba384d716dfb775b80d33d360f42dc73fa436a4
        "update-formula.yml and formula-check.yml require velnor-ci 0.1.132 or newer, which velnor-ci {version} lacks; pin a newer release with velnor-gen pin-helper"
    )
}

pub(super) fn fmt_version_free(
    error: &super::GenerateError,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    match error {
        super::GenerateError::MiseVersion(error) => {
            write!(f, "{}: {error}", velnor_model::MISE_VERSION_PATH)
        }
        super::GenerateError::MiseVersionNotText => write!(
            f,
            "{} must be a regular UTF-8 file",
            velnor_model::MISE_VERSION_PATH
        ),
        super::GenerateError::MiseLockTooNew { found, mise, max } => write!(
            f,
            "mise.lock: lockfile_version {found} is newer than lockfile_version {max}, the highest that mise {mise} (the mise Velnor pins for runners) reads, so every runner job would fail; regenerate mise.lock with mise {mise} (`mise install mise@{mise}`, then `mise lock --upgrade` with that version) or raise the pin in {}",
            velnor_model::MISE_VERSION_PATH
        ),
        super::GenerateError::MiseLockFormatInvalid => f.write_str("mise.lock: lockfile_version must be a non-negative integer that fits in 32 bits (mise parses it as such and fails every runner job otherwise); regenerate mise.lock with the pinned mise"),
        super::GenerateError::ExternalWorkflow(error) => error.fmt(f),
        super::GenerateError::Image(error) => error.fmt(f),
        super::GenerateError::JobAuthority(error) => error.fmt(f),
        super::GenerateError::Homebrew(error) => error.fmt(f),
        super::GenerateError::DeltaStagingCollision(path) => {
            write!(f, "tracked path {path} collides with delta cache staging")
        }
        super::GenerateError::Detect(error) => error.fmt(f),
        super::GenerateError::ExcludedLockRun(finding) => f.write_str(&finding.message()),
        super::GenerateError::IncompatibleHelper(version) => {
            write!(f, "{}", super::incompatible_helper(version))
        }
        super::GenerateError::Release(error) => error.fmt(f),
        super::GenerateError::ReleaseFileNotUtf8(path) => write!(f, "{path} is not UTF-8 text"),
        super::GenerateError::NoReleaseConfig => write!(
            f,
            "{} does not exist; there is no release to describe",
            velnor_model::RELEASE_CONFIG_PATH
        ),
        super::GenerateError::Rules(violations) => fmt_rules(f, violations),
        super::GenerateError::HostedRunnerRefused {
            workflow,
            job,
            label,
        } => write!(
            f,
            "self_hosted_only = true, but job {job} of {workflow} runs on the GitHub-hosted label {label}: point the key that names its runner at a self-hosted label, or turn off the feature that needs a GitHub-hosted runner (see \"Self-hosted only\" in generator/CONFIG.md)"
        ),
        super::GenerateError::ReusableCallRefused {
            workflow,
            job,
            uses,
        } => write!(
            f,
            "self_hosted_only = true, but job {job} of {workflow} calls {uses}, a reusable workflow this generator does not write and cannot check for a GitHub-hosted runner: declare the callee in .velnor/workflows.toml and call it by its declared file (see \"Self-hosted only\" in generator/CONFIG.md)"
        ),
        super::GenerateError::PreviewWorkflowTaken => write!(
            f,
            "{} is taken by another generated workflow",
            velnor_model::PREVIEW_WORKFLOW_PATH
        ),
        _ => unreachable!(),
    }
}
