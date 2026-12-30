// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::{self, Display};

use velnor_model::helper_gates::{
    PRIVATE_HANDOFF_HELPER, PRIVATE_SOURCES_HELPER, VERDICT_RECORD_HELPER,
};
use velnor_model::{HelperVersion, RepoPath};
use velnor_render::RuleViolation;

pub(super) fn fmt_private_sources_floor(
    f: &mut fmt::Formatter<'_>,
    version: &HelperVersion,
) -> fmt::Result {
    let (major, minor, patch) = PRIVATE_SOURCES_HELPER.first();
    write!(
        f,
        "[private_sources] requires velnor-ci {major}.{minor}.{patch} or later, but velnor-ci {version} is pinned: older helpers run repository code before the private App key is used; pin a newer release with velnor-gen pin-helper"
    )
}

pub(super) fn fmt_private_handoff_floor(
    f: &mut fmt::Formatter<'_>,
    version: &HelperVersion,
) -> fmt::Result {
    let (major, minor, patch) = PRIVATE_HANDOFF_HELPER.first();
    write!(
        f,
        "the sealed private-sources hand-off requires velnor-ci {major}.{minor}.{patch} or later, but velnor-ci {version} is pinned; pin a newer release with velnor-gen pin-helper"
    )
}

pub(super) fn fmt_preflight_app_floor(
    f: &mut fmt::Formatter<'_>,
    version: &HelperVersion,
) -> fmt::Result {
    let (major, minor, patch) = VERDICT_RECORD_HELPER.first();
    write!(
        f,
        "velnor-ci {version} does not accept --app on release preflight, which the generated release workflow passes; pin velnor-ci {major}.{minor}.{patch} or later with `velnor-gen pin-helper {major}.{minor}.{patch}`"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivateSourcesRefusal {
    HandoffKeys(HelperVersion),
    TrustedRunner,
    CratesMirror,
    DuplicateJobName(String),
    RecipientCycle(Vec<String>),
    ProducerNotHosted {
        label: String,
        source: &'static str,
    },
    ProducerSharesPool {
        workflow: RepoPath,
        job: String,
        label: String,
    },
}

impl fmt::Display for PrivateSourcesRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HandoffKeys(version) => write!(
                f,
                "velnor-ci {version} seals the private sources of each job, so [private_sources] needs `environment` and `signing_public_key`"
            ),
            Self::DuplicateJobName(name) => write!(
                f,
                "two jobs that compile private sources can be named `{name}` in one run: the sealed hand-off finds each job by its name, so give them different names"
            ),
            Self::RecipientCycle(jobs) => write!(
                f,
                "[private_sources] creates a dependency cycle through recipient jobs: {}",
                jobs.join(" -> ")
            ),
            Self::ProducerNotHosted { label, source } => write!(
                f,
                "the private-sources job runs on the GitHub-hosted label {label}, but {source} declares {label} self-hosted (`hosted = false`): it would hold the App key and the signing key on that pool; use another label for the self-hosted runner, declare it `hosted = true`, or set [private_sources] `runner` to a label whose runners are ephemeral"
            ),
            Self::ProducerSharesPool { workflow, job, label } => write!(
                f,
                "job {job} of {workflow} waits for its private sources on {label}, the self-hosted label that the private-sources job needs too: when such jobs fill the pool, each waits for a job that cannot start; set [private_sources] `runner` to a label that no job with private sources uses"
            ),
            Self::CratesMirror => f.write_str(
                "[private_sources] with the sealed hand-off cannot be combined with [crates_mirror]: the private-sources job would fetch from crates.io while the compiling job reads the mirror",
            ),
            Self::TrustedRunner => f.write_str(
                "[private_sources] with the sealed hand-off cannot be combined with a trusted_runner: the private-sources job does not run on a trusted pool",
            ),
        }
    }
}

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
