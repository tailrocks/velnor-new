// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::error::Reason;

const REUSE_WITHOUT_PLAN_JOB: &str = "ci.reuse_pr_verdict needs a workflow with a plan job (more than one job): the queue run reads the verdict in the plan job";
const CANCEL_PUSH_WITHOUT_COVERAGE: &str = "ci.cancel_superseded_push needs on_main = \"everything\": with on_main = \"affected\" a push run judges only its own commits, so a cancelled run would leave its changes, and the checks only a push runs, unchecked on the default branch; a merge queue does not cover a direct push that bypasses it";

impl Reason {
    fn fmt_nested_target_dir(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidNestedTargetDir { value, fault } => {
                let issue = match fault {
                    crate::error::NestedTargetDirFault::Absolute => "must be relative",
                    crate::error::NestedTargetDirFault::ParentTraversal => "must not contain `..`",
                    crate::error::NestedTargetDirFault::NotNormalized => "must be normalized",
                    crate::error::NestedTargetDirFault::TargetRoot => {
                        "must be below the target root"
                    }
                    crate::error::NestedTargetDirFault::Profile => {
                        "must not overlap a Cargo profile directory"
                    }
                    crate::error::NestedTargetDirFault::SingleComponent => {
                        "needs two or more path components"
                    }
                    crate::error::NestedTargetDirFault::Duplicate => "is duplicated",
                    crate::error::NestedTargetDirFault::NotDirectory => {
                        "must be an existing directory and not a symlink"
                    }
                };
                write!(f, "nested_target_dirs entry {value:?} {issue}")
            }
            _ => Ok(()),
        }
    }

    fn fmt_build_target(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UndeclaredTarget(target) => write!(
                f,
                "build.target names {target}, which rust-toolchain.toml does not list in targets; the generated jobs install only the declared targets"
            ),
            Self::HostTupleVersion(version) => write!(
                f,
                "build.target uses host-tuple, which Cargo does not support in Rust {version}; use Rust 1.91.0 or newer"
            ),
            _ => Ok(()),
        }
    }

    fn fmt_inputs(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OverlappingRules { non_input, input } => write!(
                f,
                "non_inputs entry {non_input} overlaps inputs entry {input}; a path cannot select nothing and select packages"
            ),
            Self::UnknownInputPackage(package) => write!(
                f,
                "inputs names {package}, which is not a package of this repository"
            ),
            Self::GeneratorHostTuple(version) => write!(
                f,
                "from_source builds velnor-gen with --target host-tuple, which Cargo does not support in Rust {version}; use Rust 1.91.0 or newer"
            ),
            Self::GeneratorPackage { found } => write!(
                f,
                "from_source builds velnor-gen from this repository, so exactly one Cargo workspace member must be named velnor-gen; found {found}"
            ),
            Self::AmbiguousNextestHarness(entry) => write!(
                f,
                "nextest_harnesses names {entry}, which more than one test target declares"
            ),
            Self::UnknownNextestHarness(entry) => write!(
                f,
                "nextest_harnesses names {entry}, which is not a test target with harness = false"
            ),
            Self::UntrackedManifest => f.write_str(
                "is a workspace member that git does not track; run `git add` on it so its harness = false tests are seen",
            ),
            Self::HelperRegistryRequired(source) => write!(
                f,
                "is required while {source} is tracked: the Helper gates job judges every gate change against it, so restore it from the base"
            ),
            Self::LockLine(line) => write!(f, "line {line} is not `path<TAB>package` or `path<TAB>package<TAB>manifest`"),
            Self::UnknownLockedPackage(package) => write!(
                f,
                "lists {package}, which is not a package of this repository; run `velnor-ci inputs audit --write` after a build of all targets"
            ),
            Self::UnknownRoot(root) => write!(
                f,
                "has times for {root}, which is not a Cargo root of this repository; run `velnor-ci timings --repo owner/name` again"
            ),
            _ => Ok(()),
        }
    }

    fn fmt_setup(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::PolicyDenyWithoutConfig => f.write_str(
                "[policy] deny = true needs a cargo-deny config (deny.toml, .deny.toml, .cargo/deny.toml or .config/deny.toml) that the lane can read; add one, or remove deny = true",
            ),
            Self::PolicyGateWithoutLane => f.write_str(
                "[policy] gate_on_plan = true needs a policy lane to plan for: a cargo-deny config with cargo-deny pinned, or cargo-machete pinned in mise.toml; enable one, or remove gate_on_plan",
            ),
            Self::UnpinnedTool(tool) => write!(
                f,
                "is present but {tool} is not pinned in mise.toml, so the policy lane could not run it; pin it there"
            ),
            Self::HelperBox(path) => write!(
                f,
                "helper.path is {path}, which is not a Cargo root with the package velnor-ci"
            ),
            Self::PrCiWithSkipDraft => f.write_str(
                "pr_ci = \"label\" and skip_draft_pull_requests = true both decide what a draft pull request runs; remove skip_draft_pull_requests, because pr_ci = \"label\" already runs nothing on a draft",
            ),
            Self::MbxRemotePrivate(cause) => write!(
                f,
                "cache.mbx_remote is refused: the remote cache would hold output compiled from private dependencies ({cause}); remove cache.mbx_remote"
            ),
            Self::MbxOffConflict(key) => write!(
                f,
                "cache.mbx = false turns mbx off, but {key} needs it; remove one of them"
            ),
            Self::PublicSourceOverlap(repository) => write!(
                f,
                "{repository} is listed in both [private_sources] and [public_sources]; a repository is private or public, so remove it from one of them"
            ),
            Self::PublicSourcesUnused(repositories) => write!(
                f,
                "[public_sources].git lists {repositories}, which no Cargo.lock locks as a git dependency pinned to a full commit on github.com; remove it"
            ),
            _ => Ok(()),
        }
    }

    fn fmt_cargo_config(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BuildExecutable => f.write_str(
                "build.rustc, build.rustdoc and the build wrappers replace the programs the checks run; remove them",
            ),
            Self::CargoCredentialProvider(key) => write!(
                f,
                "{key} names a program or alias that cargo runs when it publishes, with the release token in its environment; remove it, or use one of cargo:token, cargo:wincred, cargo:macos-keychain or cargo:libsecret"
            ),
            Self::LockedUrlCredentials(name) => write!(
                f,
                "{name} is locked from an https URL with credentials in it, which the private_sources token cannot replace, so git could not fetch it; lock it from a plain https URL (the token supplies the credentials) or an ssh URL"
            ),
            Self::CapLints => f.write_str(
                "rustflags or rustdocflags with --cap-lints, --force-warn or an @file argument could let the lint or documentation step pass with warnings; remove it",
            ),
            Self::TargetDirOutside(value) => write!(
                f,
                "build.target-dir is {value:?}, which is not a plain folder inside the repository below its root (a leading ~ or a {{placeholder}} is not modelled); the target cache can only save a folder of the checkout, so name one"
            ),
            Self::TargetDirOverlap(value) => write!(f, "build.target-dir {value:?} overlaps tracked checkout content or repository control paths; use an untracked build directory"),
            Self::RuntimeTargetDir { used, rendered } => write!(
                f,
                "puts the target directory at {used}, but the generated workflow caches {rendered}, so cargo would write outside the cached target path: restore the generated target directory, or commit the change and regenerate"
            ),
            Self::BuildDirKey(key) => write!(
                f,
                "{key} is not supported: the target cache cannot model a separate build directory, so remove it"
            ),
            Self::RustdocflagsString => f.write_str(
                "rustdoc flags must be set as an array in build.rustdocflags, not as a string and not per target: the generated documentation step adds -D warnings there with --config",
            ),
            Self::CargoConfigInclude => f.write_str(
                "include is not supported: velnor-gen must see every cargo setting that reaches the generated steps, so move the included settings into this file",
            ),
            _ => Ok(()),
        }
    }

    fn fmt_mise(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MiseOverridesFlags(name) => write!(
                f,
                "{name} is not supported: mise-action installs tools and exports this configuration's environment to every step, where plugins or variables can replace or weaken a check; set cargo and rustup settings in the cargo configuration or the toolchain file"
            ),
            Self::MiseTemplate => f.write_str(
                "templates are not supported: mise evaluates them while installing tools and can execute commands that replace or weaken a check; use literal configuration values"
            ),
            Self::OtherMiseConfig => f.write_str(
                "is a mise configuration that mise-action loads too; velnor-gen checks only mise.toml and .mise.toml, so move its settings there",
            ),
            _ => Ok(()),
        }
    }
}

fn invalid_value(f: &mut fmt::Formatter<'_>, key: &str, value: &str) -> fmt::Result {
    write!(f, "invalid value {value:?} for {key}")?;
    match velnor_model::refused_runner_label(value) {
        Some(refusal) => write!(f, ": {refusal}"),
        None => Ok(()),
    }
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotUtf8 => f.write_str("is not UTF-8"),
            Self::Syntax(message) => f.write_str(message.trim_end()),
            Self::UnknownKey(key) => write!(f, "unknown key {key}"),
            Self::InvalidNestedTargetDir { .. } => self.fmt_nested_target_dir(f),
            Self::MissingTable(table) => write!(f, "missing table [{table}]"),
            Self::MissingKey(key) => write!(f, "missing key {key}"),
            Self::InvalidValue { key, value } => invalid_value(f, key, value),
            Self::ReuseWithoutPlanJob => f.write_str(REUSE_WITHOUT_PLAN_JOB),
            Self::CancelPushWithoutCoverage => f.write_str(CANCEL_PUSH_WITHOUT_COVERAGE),
            Self::UnsupportedGlob { key, value } => fmt_unsupported_glob(f, key, value),
            Self::Hosting(error) => error.fmt(f),
            Self::OutOfRange {
                key,
                value,
                min,
                max,
            } => write!(f, "{key} must be between {min} and {max}, got {value}"),
            Self::UnmatchedExclude(glob) => {
                write!(f, "exclude entry {glob} matches no tracked Cargo.toml")
            }
            Self::FeatureForwardedThroughTargetTable { dependency, feature } => {
                fmt_forwarded_feature(f, dependency, feature)
            }
            Self::HelperLock(error) | Self::CargoLock(error) => error.fmt(f),
            Self::OverlappingRules { .. }
            | Self::UnknownInputPackage(_)
            | Self::AmbiguousNextestHarness(_)
            | Self::UnknownNextestHarness(_)
            | Self::UntrackedManifest
            | Self::HelperRegistryRequired(_)
            | Self::LockLine(_)
            | Self::UnknownLockedPackage(_)
            | Self::UnknownRoot(_) | Self::GeneratorPackage { .. } | Self::GeneratorHostTuple(_) => self.fmt_inputs(f),
            Self::UnknownTestGroupRoot(_)
            | Self::TestGroupWithoutNextest(_)
            | Self::TestGroupFilter(_)
            | Self::PartitionsWithoutNextest(_)
            | Self::TestGroupArtifact { .. }
            | Self::ArtifactNameTaken(_)
            | Self::TestGroupRestoreWithoutCargo(_)
            | Self::TestGroupsWithPrivateSources => self.fmt_test_groups(f),
            Self::UnknownTestLaneRoot(_)
            | Self::TestLaneWithoutNextest(_)
            | Self::UnknownTestLanePackage(_)
            | Self::TestLaneFeatureConflict { .. }
            | Self::ExclusiveLane(_)
            | Self::UnknownWorkspaceFeature { .. }
            | Self::TestLaneDuplicatesWorkspaceFeatures { .. }
            | Self::GatedHarnessWithWorkspaceFeatures { .. } => self.fmt_test_lane(f),
            Self::UnknownRootTimeoutRoot(root) => unknown_root(f, "root_timeouts", root),
            Self::UnknownCheckConfigurationsRoot(root) => {
                unknown_root(f, "check_configurations", root)
            }
            Self::UnknownTestSetupRoot(root) => unknown_root(f, "test_setup", root),
            Self::RustdocflagsString => f.write_str(
                "rustdoc flags must be set as an array in build.rustdocflags, not as a string and not per target: the generated documentation step adds -D warnings there with --config",
            ),
            Self::MiseOverridesFlags(_) | Self::MiseTemplate | Self::OtherMiseConfig => {
                self.fmt_mise(f)
            }
            Self::UndeclaredTarget(_) | Self::HostTupleVersion(_) => self.fmt_build_target(f),
            Self::CargoEnv(name) => write!(
                f,
                "[env] sets {name}: cargo passes it to the compilers and clippy the checks run, and with force = true it replaces what the step sets, so a check could pass without checking; remove it, or set it without force and with a name that does not start with CLIPPY, RUST or CARGO"
            ),
            _ => fmt_tail(self, f),
        }
    }
}

fn fmt_unsupported_glob(f: &mut fmt::Formatter<'_>, key: &str, value: &str) -> fmt::Result {
    write!(
        f,
        "{key} entry {value:?} uses ?, [ or ]; only * and ** are supported in a glob"
    )
}

fn fmt_forwarded_feature(
    f: &mut fmt::Formatter<'_>,
    dependency: &str,
    feature: &str,
) -> fmt::Result {
    write!(
        f,
        concat!(
            "a feature of this package is turned on only through the dependency {dependency} ",
            "of a sibling, which is declared under a [target.*] table; cargo enables it on ",
            "some platforms only, so velnor-gen cannot tell whether the harness = false ",
            "target needing {feature} is built"
        ),
        dependency = dependency,
        feature = feature,
    )
}

fn fmt_tail(reason: &Reason, f: &mut fmt::Formatter<'_>) -> fmt::Result {
    match reason {
        Reason::UnpinnedTool(_)
        | Reason::PolicyDenyWithoutConfig
        | Reason::PolicyGateWithoutLane
        | Reason::HelperBox(_)
        | Reason::MbxRemotePrivate(_)
        | Reason::MbxOffConflict(_)
        | Reason::PublicSourceOverlap(_)
        | Reason::PublicSourcesUnused(_)
        | Reason::PrCiWithSkipDraft => reason.fmt_setup(f),
        Reason::BuildExecutable
        | Reason::CargoCredentialProvider(_)
        | Reason::LockedUrlCredentials(_)
        | Reason::CapLints
        | Reason::TargetDirOutside(_)
        | Reason::TargetDirOverlap(_)
        | Reason::BuildDirKey(_)
        | Reason::RuntimeTargetDir { .. }
        | Reason::CargoConfigInclude => reason.fmt_cargo_config(f),
        Reason::DuplicateGroup(_)
        | Reason::GroupRootTwice { .. }
        | Reason::UnknownGroupRoot(_)
        | Reason::GroupNameTaken(_)
        | Reason::GroupHelper
        | Reason::GroupShape
        | Reason::GroupTestGroups(_)
        | Reason::Lint(_)
        | Reason::LintDuplicate(_)
        | Reason::LintKeyForeign { .. } => reason.fmt_config(f),
        Reason::InvalidPatch(key) => write!(
            f,
            "{key} must be a table whose path is a folder in the repository"
        ),
        _ => Ok(()),
    }
}

fn unknown_root(f: &mut fmt::Formatter<'_>, key: &str, root: &str) -> fmt::Result {
    write!(
        f,
        "{key} names the root {root}, which is not a Cargo root of this repository; name the folder of a root's Cargo.toml, or . for the repository root"
    )
}
