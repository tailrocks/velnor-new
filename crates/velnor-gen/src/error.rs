// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use velnor_model::{
    HelperVersion, PRIVATE_CACHE_RECHECK_HELPER, PRIVATE_SOURCES_HELPER, RELEASE_CONFIG_PATH,
    RepoPath,
};
use velnor_release::{HomebrewError, ReleaseError};
use velnor_render::RuleViolation;
use velnor_rust::{DetectError, MAX_SOURCE_ROOTS, MetadataFileError};
use velnor_workflows::WorkflowsError;

use crate::helper_gate::REQUIRED_CHECK_HELPER;
use crate::{
    COMPATIBLE_HELPER_SERIES, FILE_TASK_HELPER, HELPER_MINIMUM, NEXTEST_WEAKENINGS_HELPER,
};

mod display;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GenerateError {
    MiseVersion(velnor_model::UnknownMiseVersion),
    MiseVersionNotText,
    MiseLockTooNew {
        found: i64,
        mise: &'static str,
        max: u32,
    },
    MiseLockFormatInvalid,
    Detect(DetectError),
    IncompatibleHelper(HelperVersion),
    Release(ReleaseError),
    ReleaseFileNotUtf8(RepoPath),
    NoReleaseConfig,
    RulesetNeedsDefaultApp {
        slug: String,
    },
    ReleaseToolchainPath,
    ReleaseToolMissing {
        tool: &'static str,
        runner: &'static str,
    },
    ReleaseToolRepeated {
        tool: &'static str,
        runner: &'static str,
    },
    ReleaseToolKeyNotAccepted {
        tool: &'static str,
        runner: &'static str,
        keys: &'static [&'static str],
    },
    ReleaseToolVersionNotExact {
        tool: &'static str,
        runner: &'static str,
        version: String,
    },
    ReleaseLockfileDisabled {
        path: RepoPath,
    },
    ZigbuildTaskWithImages,
    HelperNotPinned,
    GeneratorNotLocked(HelperVersion),
    GeneratorLockLacksMacos {
        version: HelperVersion,
        runner: String,
    },
    GeneratorMacosX64 {
        runner: String,
    },
    HelperTooOld(HelperVersion),
    NextestWeakeningHelperTooOld(HelperVersion),
    FileTaskHelperTooOld(HelperVersion),
    ConfigKeyHelperTooOld {
        file: String,
        key: &'static str,
        value: Option<&'static str>,
        first: (u64, u64, u64),
        pinned: HelperVersion,
    },
    RequiredCheckHelperTooOld(HelperVersion),
    InputsLockHelperTooOld(HelperVersion),
    BudgetModesHelperTooOld(HelperVersion),
    ApartLaneHelperTooOld(HelperVersion),
    ApartWasteHelperTooOld(HelperVersion),
    MergeGroupHelperTooOld(HelperVersion),
    DocsHelperTooOld(HelperVersion),
    CheckAloneHelperTooOld(HelperVersion),
    TooManySourceRoots(usize),
    CleanupRunnerNeverAdmitsWorkflowRun {
        runner: String,
    },
    HelperLockLacksMacos {
        version: HelperVersion,
        runner: String,
    },
    VersionGroupsHelperTooOld(HelperVersion),
    MachoHelperTooOld(HelperVersion),
    PrivateSourcesHelperTooOld(HelperVersion),
    PrivateCacheRecheckHelperTooOld(HelperVersion),
    PrivateHandoffHelperTooOld(HelperVersion),
    PrivateSources(PrivateSourcesRefusal),
    HostedLabelWritten {
        key: &'static str,
        label: String,
    },
    GateRunnerRunsReleaseCheck(String),
    HostedRunnerRefused {
        workflow: RepoPath,
        job: String,
        label: String,
    },
    ReusableCallRefused {
        workflow: RepoPath,
        job: String,
        uses: String,
    },
    MacosRunnerHelperMissing,
    Metadata(MetadataFileError),
    Workflows(WorkflowsError),
    Rules(Vec<RuleViolation>),
    DeltaStagingCollision(RepoPath),
    ExternalWorkflow(ExternalWorkflowError),
    ExcludedLockRun(velnor_rust::ExcludedLockFinding),
    Image(crate::ImageError),
    JobAuthority(crate::JobAuthorityError),
    Homebrew(HomebrewError),
    HomebrewHelperTooOld(HelperVersion),
    PreviewWorkflowTaken,
}

fn fmt_private_sources_floor(f: &mut fmt::Formatter<'_>, version: &HelperVersion) -> fmt::Result {
    let (major, minor, patch) = PRIVATE_SOURCES_HELPER;
    write!(
        f,
        "[private_sources] requires velnor-ci {major}.{minor}.{patch} or later, but velnor-ci {version} is pinned: older helpers run repository code before the private App key is used; pin a newer release with velnor-gen pin-helper"
    )
}

fn fmt_private_cache_recheck_floor(
    f: &mut fmt::Formatter<'_>,
    version: &HelperVersion,
) -> fmt::Result {
    let (major, minor, patch) = PRIVATE_CACHE_RECHECK_HELPER;
    write!(
        f,
        "private cache saves require velnor-ci {major}.{minor}.{patch} or later to recheck repository visibility before each save, but velnor-ci {version} is pinned; pin a newer release with velnor-gen pin-helper"
    )
}

fn fmt_private_handoff_floor(f: &mut fmt::Formatter<'_>, version: &HelperVersion) -> fmt::Result {
    let (major, minor, patch) = velnor_model::PRIVATE_HANDOFF_HELPER;
    write!(
        f,
        "the sealed private-sources hand-off requires velnor-ci {major}.{minor}.{patch} or later, but velnor-ci {version} is pinned; pin a newer release with velnor-gen pin-helper"
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrivateSourcesRefusal {
    HandoffKeys(HelperVersion),
    TrustedRunner,
    CratesMirror,
    DuplicateJobName(String),
    RecipientCycle(Vec<String>),
    ProducerNotHosted { label: String, source: &'static str },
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
            Self::CratesMirror => f.write_str(
                "[private_sources] with the sealed hand-off cannot be combined with [crates_mirror]: the private-sources job would fetch from crates.io while the compiling job reads the mirror",
            ),
            Self::TrustedRunner => f.write_str(
                "[private_sources] with the sealed hand-off cannot be combined with a trusted_runner: the private-sources job does not run on a trusted pool",
            ),
        }
    }
}

impl fmt::Display for GenerateError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HomebrewHelperTooOld(version) => display::fmt_homebrew_floor(f, version),
            Self::RulesetNeedsDefaultApp { slug } => write!(f, "release: the release tag rulesets name the velnor-release App as their bypass actor; {RELEASE_CONFIG_PATH} sets release_app_slug {slug:?}, whose App id velnor-gen does not know"),
            Self::ReleaseToolMissing { .. }
            | Self::ReleaseToolRepeated { .. }
            | Self::ReleaseToolKeyNotAccepted { .. }
            | Self::ReleaseToolVersionNotExact { .. } => fmt_release_tool_error(self, f),
            Self::ZigbuildTaskWithImages => f.write_str("`zigbuild_tools_task` of .velnor/release.toml cannot be used with `[[image]]`: images compile with the zig and cargo-zigbuild of the top-level mise tools, so pinning them does not help; remove `zigbuild_tools_task`"),
            Self::ReleaseLockfileDisabled { path } => write!(f, "{path}: release builds with cargo zigbuild require mise lockfiles to be enabled"),
            Self::ReleaseToolchainPath => f.write_str(
                "rust-toolchain.toml names a toolchain path, so rustup would run a cargo from the repository with the release App token in scope; name a channel instead",
            ),
            Self::GeneratorNotLocked(v) => write!(f, "{}", generator_not_locked(v)),
            Self::GeneratorLockLacksMacos { version, runner } => write!(
                f,
                "the generated-check lint on the macOS runner `{runner}` installs the pinned velnor-gen archive, but the velnor-gen entry of velnor-ci {version} in .velnor/rust-ci.lock has no macos-arm64 digest; pin a release that lists a macos-arm64 velnor-gen archive with `velnor-gen pin-helper <version>`, or use a Linux runner"
            ),
            Self::GeneratorMacosX64 { runner } => write!(
                f,
                "the generated-check lint on the macOS x64 runner `{runner}` would install a velnor-gen archive, but velnor-gen ships only linux and macos-arm64 archives; use a Linux runner or a macOS arm64 runner",
            ),
            Self::CleanupRunnerNeverAdmitsWorkflowRun { runner } => write!(f, "the cache cleanup workflow triggers on `workflow_run`, which the runner `{runner}` never admits, so its run would stay queued; set `cleanup_runner` in .velnor/rust-ci.toml to a runner that admits `workflow_run`"),
            Self::HelperNotPinned => f.write_str(
                "velnor-ci is not pinned: every generated job runs it, so pin a release with `velnor-gen pin-helper <version>`",
            ),
            Self::HelperTooOld(version) => fmt_helper_floor(
                f,
                version,
                "is older than this generator supports",
                HELPER_MINIMUM,
            ),
            Self::NextestWeakeningHelperTooOld(version) => fmt_helper_floor(
                f,
                version,
                "does not report inherited Nextest settings or platform default-filter overrides",
                NEXTEST_WEAKENINGS_HELPER,
            ),
            Self::FileTaskHelperTooOld(version) => write!(f, "{}", file_task_too_old(version)),
            Self::ConfigKeyHelperTooOld { file, key, value, first: (major, minor, patch), pinned } => write!(
                f,
                "velnor-ci {pinned} does not accept the `{}` key of {file}; pin velnor-ci {major}.{minor}.{patch} or later with `velnor-gen pin-helper {major}.{minor}.{patch}`, or remove the key",
                key_text(key, *value)
            ),
            Self::RequiredCheckHelperTooOld(v) => write!(f, "{}", required_check_too_old(v)),
            Self::TooManySourceRoots(roots) => write!(
                f,
                "the repository has {roots} Cargo roots, and the shared Sources cache makes every saving lane fetch every root, which keeps the generated workflow within its size limit only up to {MAX_SOURCE_ROOTS} roots; reduce the Cargo roots to {MAX_SOURCE_ROOTS} or fewer, or pin velnor-ci 0.1.88 or later with `velnor-gen pin-helper 0.1.88`, whose `velnor-ci sources fetch --roots` replaces the per-root steps (tailrocks/velnor-new#1362)"
            ),
            Self::InputsLockHelperTooOld(version) => write!(f, "velnor-ci {version} cannot read the manifest column of .velnor/rust-inputs.lock; pin velnor-ci 0.1.101 or later with `velnor-gen pin-helper 0.1.101`, or write the lock under the older pin"),
            Self::BudgetModesHelperTooOld(v) => write!(f, "{}", modes_too_old(v)),
            Self::ApartLaneHelperTooOld(version) => write!(
                f,
                "velnor-ci {version} refuses an exclusive test_lane with its own runner that builds only with features workspace_features already turns on; pin velnor-ci 0.1.120 or later with `velnor-gen pin-helper 0.1.120`, or add a feature of its own to the lane"
            ),
            Self::ApartWasteHelperTooOld(version) => write!(
                f,
                "velnor-ci {version} counts a unit built on the runner of an exclusive test_lane and again in the root job as a repeated compilation; pin velnor-ci 0.1.123 or later with `velnor-gen pin-helper 0.1.123`"
            ),
            Self::MergeGroupHelperTooOld(version) => write!(
                f,
                "velnor-ci {version} cannot tell whether a merge_group run passed, which skip_push_after_merge_group needs; pin velnor-ci 0.1.103 or later with `velnor-gen pin-helper 0.1.103`"
            ),
            Self::DocsHelperTooOld(version) => write!(
                f,
                "velnor-ci {version} does not know the docs key of .velnor/rust-ci.toml; pin velnor-ci 0.1.97 or later with `velnor-gen pin-helper 0.1.97`"
            ),
            Self::CheckAloneHelperTooOld(version) => write!(
                f,
                "velnor-ci {version} does not know the check_alone key of .velnor/rust-ci.toml; pin velnor-ci 0.1.97 or later with `velnor-gen pin-helper 0.1.97`"
            ),
            Self::HelperLockLacksMacos { version, runner } => write!(
                f,
                "the runner `{runner}` is a macOS runner, but the velnor-ci {version} in .velnor/rust-ci.lock has no macos-arm64 digest, so `actions/setup-velnor` would fail before velnor-ci runs; pin a release that lists a macos-arm64 digest with `velnor-gen pin-helper <version>`, or use a Linux runner"
            ),
            Self::VersionGroupsHelperTooOld(version) => write!(
                f,
                "velnor-ci {version} cannot record the members of a release-plz version_group as one release; pin velnor-ci 0.1.97 or later with `velnor-gen pin-helper 0.1.97`"
            ),
            Self::MachoHelperTooOld(version) => write!(
                f,
                "a macOS release build runs velnor-ci release check-macho, which velnor-ci {version} lacks; pin a newer release with velnor-gen pin-helper"
            ),
            Self::PrivateSourcesHelperTooOld(version) => fmt_private_sources_floor(f, version),
            Self::PrivateCacheRecheckHelperTooOld(version) => {
                fmt_private_cache_recheck_floor(f, version)
            }
            Self::PrivateHandoffHelperTooOld(version) => fmt_private_handoff_floor(f, version),
            Self::PrivateSources(refusal) => refusal.fmt(f),
            Self::HostedLabelWritten { key, label } => write!(
                f,
                "self_hosted_only = true, but `{key}` names the GitHub-hosted label {label}: name a self-hosted label or remove the key"
            ),
            Self::GateRunnerRunsReleaseCheck(label) => write!(f, "a `[[checks]]` entry of release.toml runs on {label}, the gate_runner of rust-ci.toml, which would run its own jobs beside the Required and Cache maintenance jobs"),
            Self::MacosRunnerHelperMissing => write!(
                f,
                "a macOS release build on macos-15 needs velnor-ci, whose pinned release has no macos-arm64 archive; pin a release that ships one with velnor-gen pin-helper"
            ),
            Self::Metadata(error) => error.fmt(f),
            Self::Workflows(error) => error.fmt(f),
            _ => display::fmt_version_free(self, f),
        }
    }
}

fn file_task_too_old(version: &HelperVersion) -> String {
    let (major, minor, patch) = FILE_TASK_HELPER;
    format!(
        "velnor-ci {version} does not treat the file named by a lint's `./<path>` mise task as a lint input, so a pull request that edits only that file would skip the lint; pin velnor-ci {major}.{minor}.{patch} or later with `velnor-gen pin-helper {major}.{minor}.{patch}`"
    )
}

fn fmt_release_tool_error(error: &GenerateError, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match error {
        GenerateError::ReleaseToolMissing { tool, runner } => write!(f, "release: mise.toml and mise.lock must pin `{tool}` on `{runner}` for the zigbuild compile of the release binaries"),
        GenerateError::ReleaseToolRepeated { tool, runner } => write!(f, "release: mise.toml lists `{tool}` under more than one key on `{runner}`; keep one"),
        GenerateError::ReleaseToolKeyNotAccepted { tool, runner, keys } => write!(f, "release: mise.toml pins `{tool}` under a key other than the accepted one on `{runner}`; use {}", one_of(keys)),
        GenerateError::ReleaseToolVersionNotExact { tool, runner, version } => write!(f, "release: mise.toml must pin `{tool}` to an exact version such as 1.2.3 on `{runner}`, not `{version}`"),
        _ => unreachable!(),
    }
}

fn fmt_helper_floor(
    f: &mut fmt::Formatter<'_>,
    version: &HelperVersion,
    reason: &str,
    floor: (u64, u64, u64),
) -> fmt::Result {
    let (major, minor, patch) = floor;
    write!(
        f,
        "velnor-ci {version} {reason}; pin velnor-ci {major}.{minor}.{patch} or later with `velnor-gen pin-helper {major}.{minor}.{patch}`"
    )
}

impl std::error::Error for GenerateError {}

impl From<DetectError> for GenerateError {
    fn from(error: DetectError) -> Self {
        Self::Detect(error)
    }
}

fn key_text(key: &str, value: Option<&str>) -> String {
    match value {
        Some(value) => format!("{key} = \"{value}\""),
        None => key.to_owned(),
    }
}

fn generator_not_locked(version: &HelperVersion) -> String {
    format!(
        "the generated-check lint installs the pinned velnor-gen archive, but .velnor/rust-ci.lock pins velnor-ci {version} without archive digests; repin with `velnor-gen pin-helper <version>` to a release that ships archives"
    )
}

fn incompatible_helper(version: &HelperVersion) -> String {
    format!(
        "velnor-ci {version} does not fit this velnor-gen, which works with velnor-ci {}.{}.x; pin a compatible release with `velnor-gen pin-helper <version>`",
        COMPATIBLE_HELPER_SERIES.0, COMPATIBLE_HELPER_SERIES.1
    )
}

fn required_check_too_old(version: &HelperVersion) -> String {
    let (major, minor, patch) = REQUIRED_CHECK_HELPER;
    format!(
        "velnor-ci {version} does not name a required_check other than Required for a merge queue run; pin velnor-ci {major}.{minor}.{patch} or later with `velnor-gen pin-helper {major}.{minor}.{patch}`"
    )
}

fn modes_too_old(version: &HelperVersion) -> String {
    format!(
        "velnor-ci {version} cannot read the selection of a run, so it cannot apply [budget.full], [budget.affected] or [budget.none]; pin velnor-ci 0.1.104 or later with `velnor-gen pin-helper 0.1.104`"
    )
}

/// A rule of `external_workflows` in `.velnor/rust-ci.toml` that the generator refuses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExternalWorkflowError {
    Missing(RepoPath),
    Generated(RepoPath),
    Collision(RepoPath),
}

impl fmt::Display for ExternalWorkflowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(path) => write!(
                f,
                "external_workflows names {path}, which does not exist; remove the entry or add the file"
            ),
            Self::Generated(path) => write!(
                f,
                "external_workflows names {path}, which velnor-gen generated and no longer writes; delete the file or remove the entry"
            ),
            Self::Collision(path) => write!(
                f,
                "external_workflows names {path}, which velnor-gen writes; a generated file cannot be external"
            ),
        }
    }
}

impl From<HomebrewError> for GenerateError {
    fn from(error: HomebrewError) -> Self {
        Self::Homebrew(error)
    }
}

impl From<crate::ImageError> for GenerateError {
    fn from(error: crate::ImageError) -> Self {
        Self::Image(error)
    }
}

pub(crate) fn one_of(keys: &[&str]) -> String {
    let quoted = |key: &&str| format!("`{key}`");
    match keys.split_last() {
        Some((last, [])) => quoted(last),
        Some((last, rest)) => format!(
            "{} or {}",
            rest.iter().map(quoted).collect::<Vec<_>>().join(", "),
            quoted(last)
        ),
        None => String::new(),
    }
}
