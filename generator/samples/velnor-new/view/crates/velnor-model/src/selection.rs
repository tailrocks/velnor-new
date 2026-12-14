// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::ids::{PackageName, RepoPath};

pub const WORKFLOW_PATH: RepoPath = RepoPath::from_static(".github/workflows/ci.yml");
pub const WORKFLOW_NAME: &str = "CI";
pub const CACHE_TRIM_WORKFLOW_PATH: RepoPath =
    RepoPath::from_static(".github/workflows/rust-cache-trim.yml");
pub const RELEASE_WORKFLOW_PATH: RepoPath = RepoPath::from_static(".github/workflows/release.yml");
pub const PREVIEW_WORKFLOW_PATH: RepoPath = RepoPath::from_static(".github/workflows/preview.yml");
pub const RELEASE_CONFIG_PATH: RepoPath = RepoPath::from_static(".velnor/release.toml");
pub const HOMEBREW_CONFIG_PATH: RepoPath = RepoPath::from_static(".velnor/homebrew.toml");
pub const HOMEBREW_WORKFLOW_PATH: RepoPath =
    RepoPath::from_static(".github/workflows/update-formula.yml");
pub const HOMEBREW_CHECK_WORKFLOW_PATH: RepoPath =
    RepoPath::from_static(".github/workflows/formula-check.yml");
pub const WORKFLOWS_CONFIG_PATH: RepoPath = RepoPath::from_static(".velnor/workflows.toml");
pub const MISE_VERSION_PATH: RepoPath = RepoPath::from_static(".velnor/mise-version");
pub const JOB_AUTHORITY_CONFIG_PATH: RepoPath = RepoPath::from_static(".velnor/job-authority.toml");
pub const JOB_AUTHORITY_INVENTORY_PATH: RepoPath =
    RepoPath::from_static(".velnor/job-authority-inventory.json");
pub const RELEASE_PLZ_FILE: &str = "release-plz.toml";
/// Recorded sample checkouts: data under this folder, never roots of the checkout that holds it.
pub const SAMPLES: &str = "generator/samples";

impl RepoPath {
    /// Whether the path is inside the recorded samples folder.
    #[must_use]
    pub fn in_samples(&self) -> bool {
        self.as_str()
            .strip_prefix(SAMPLES)
            .is_some_and(|rest| rest.starts_with('/'))
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ChangeSet {
    pub paths: BTreeSet<RepoPath>,
    pub base_files: BTreeMap<RepoPath, String>,
    pub head_files: BTreeMap<RepoPath, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    PullRequest,
    Push,
    MergeGroup,
    Schedule,
    WorkflowDispatch,
}

impl EventKind {
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::PullRequest => "pull_request",
            Self::Push => "push",
            Self::MergeGroup => "merge_group",
            Self::Schedule => "schedule",
            Self::WorkflowDispatch => "workflow_dispatch",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RustSelection {
    None,
    Some(BTreeMap<PackageName, SelectionReason>),
    All(AllTrigger),
}

impl RustSelection {
    #[must_use]
    pub fn of(packages: BTreeMap<PackageName, SelectionReason>, members: usize) -> Self {
        if packages.is_empty() {
            Self::None
        } else if packages.len() * 2 > members {
            Self::All(AllTrigger::MostPackages(packages))
        } else {
            Self::Some(packages)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SelectionReason {
    Changed(RepoPath),
    DependsOn(PackageName),
    DependsOnUnread(PackageName),
    PossiblePatchDependency(PackageName),
    Input(RepoPath),
    UnresolvedInclude(RepoPath),
    Lock(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AllTrigger {
    Event,
    ToolchainFile(RepoPath),
    CargoConfig(RepoPath),
    WorkspaceManifest,
    UnknownPath(RepoPath),
    Global(RepoPath),
    GeneratedWorkflow,
    BaseUnavailable,
    MostPackages(BTreeMap<PackageName, SelectionReason>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OptionalSteps {
    pub doctests: StepNeed,
    pub doctests_known: bool,
    pub docs: StepNeed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepNeed {
    Run,
    Skip(SkipReason),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SkipReason {
    NoDoctestLibrary,
    NoFencedDocs,
    NoDocs,
    PostMergeOnly,
}

impl fmt::Display for SkipReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NoDoctestLibrary => "no library target runs doctests",
            Self::NoFencedDocs => {
                "no doc comment has a code fence and no doc attribute sets the text"
            }
            Self::NoDocs => "no doc comment or doc attribute exists",
            Self::PostMergeOnly => {
                "docs = \"post_merge\" in .velnor/rust-ci.toml runs it only after the merge"
            }
        })
    }
}

impl fmt::Display for SelectionReason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Changed(path) => write!(f, "changed:{path}"),
            Self::DependsOn(package) => write!(f, "depends-on:{package}"),
            Self::DependsOnUnread(package) => write!(f, "depends-on-unread:{package}"),
            Self::PossiblePatchDependency(package) => {
                write!(f, "possible-patch-dependency:{package}")
            }
            Self::Input(path) => write!(f, "input:{path}"),
            Self::UnresolvedInclude(path) => write!(f, "unresolved-include {path}"),
            Self::Lock(dependency) => write!(f, "lock:{dependency}"),
        }
    }
}

impl fmt::Display for AllTrigger {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Event => f.write_str("all:event"),
            Self::ToolchainFile(path) => write!(f, "all:toolchain-file:{path}"),
            Self::CargoConfig(path) => write!(f, "all:cargo-config:{path}"),
            Self::WorkspaceManifest => f.write_str("all:workspace-manifest"),
            Self::UnknownPath(path) => write!(f, "all:unknown-path:{path}"),
            Self::Global(path) => write!(f, "all:global:{path}"),
            Self::GeneratedWorkflow => f.write_str("all:generated-workflow"),
            Self::BaseUnavailable => f.write_str("all:base-unavailable"),
            Self::MostPackages(packages) => write!(f, "all:most-packages:{}", packages.len()),
        }
    }
}
