// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::cache_prune::{artifact_hash, is_hash};
use crate::cargo_artifacts::{CargoProgress, ProgressKind};
use crate::cargo_package::PackageIdentity;
use crate::error::CiError;
use crate::report::Cache;
use crate::restored_units::RestoredUnits;
use crate::telemetry::{GraphCoverage, Invocation};

const SAVED: &str = ".velnor/producer-graph.json";
const RESTORED: &str = ".velnor/restored-producer-graph.json";
const VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Graph {
    version: u32,
    head: String,
    run_id: String,
    checkout: String,
    commands: BTreeSet<String>,
    environments: BTreeSet<String>,
    units: BTreeSet<String>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    graph: Graph,
    digest: String,
}

fn digest(value: &impl Serialize) -> Option<String> {
    serde_json::to_vec(value)
        .ok()
        .map(|bytes| crate::image_candidate::hashing::sha256_hex(&bytes))
}

fn checkout_digest(root: &Path) -> Option<String> {
    let bytes = super::inputs::git(root, &["rev-parse", "--show-toplevel"], None).ok()?;
    let checkout = std::str::from_utf8(&bytes).ok()?.trim();
    let checkout = Path::new(checkout).canonicalize().ok()?;
    digest(&checkout)
}

fn command_digest(invocation: &Invocation) -> Option<String> {
    digest(&(&invocation.root, &invocation.argv))
}

fn environment_digest(invocation: &Invocation) -> Option<String> {
    let settings: std::collections::BTreeMap<_, _> = invocation
        .execution
        .iter()
        .filter(|(name, _)| name.as_str() != "cargo-config-arguments")
        .collect();
    digest(&(settings, invocation.graph_environment.as_ref()?))
}

fn artifact_units(artifact: &crate::cargo_artifacts::CargoArtifact) -> BTreeSet<&str> {
    artifact
        .filenames
        .iter()
        .filter_map(|file| artifact_hash(file))
        .collect()
}

fn compilation_progress(progress: &[CargoProgress]) -> bool {
    progress.iter().any(|event| {
        matches!(
            event.kind,
            ProgressKind::Compiling | ProgressKind::Checking | ProgressKind::Documenting
        )
    })
}

fn formatter_check_arguments(args: &[String]) -> bool {
    match args {
        [all, check] => all == "--all" && check == "--check",
        [flag, manifest, all, check] => {
            flag == "--manifest-path"
                && Path::new(manifest)
                    .file_name()
                    .is_some_and(|name| name == "Cargo.toml")
                && all == "--all"
                && check == "--check"
        }
        _ => false,
    }
}

fn formatter_only(invocation: &Invocation) -> bool {
    invocation
        .argv
        .split_first()
        .is_some_and(|(program, args)| {
            Path::new(program)
                .file_name()
                .is_some_and(|name| name == "cargo-fmt")
                && formatter_check_arguments(args)
        })
        && invocation.artifacts.is_empty()
        && invocation.build_scripts.is_empty()
        && invocation
            .progress
            .as_deref()
            .is_some_and(|progress| !compilation_progress(progress))
}

impl Graph {
    fn capture(root: &Path, target: &Path, invocations: &[Invocation]) -> Option<Self> {
        let mut graph = Self {
            version: VERSION,
            head: super::restored_units::head(root)?,
            run_id: std::env::var("GITHUB_RUN_ID").ok()?,
            checkout: checkout_digest(root)?,
            commands: BTreeSet::new(),
            environments: BTreeSet::new(),
            units: BTreeSet::new(),
        };
        let target = target.canonicalize().ok()?;
        for invocation in invocations {
            if !invocation.capture_complete || invocation.rejected != 0 {
                return None;
            }
            if formatter_only(invocation) {
                continue;
            }
            let directory = Path::new(invocation.target_directory.as_deref()?)
                .canonicalize()
                .ok()?;
            if directory != target {
                continue;
            }
            graph.commands.insert(command_digest(invocation)?);
            graph.environments.insert(environment_digest(invocation)?);
            if invocation.artifacts.is_empty()
                && compilation_progress(invocation.progress.as_deref()?)
            {
                return None;
            }
            for artifact in &invocation.artifacts {
                let units = artifact_units(artifact);
                if units.is_empty()
                    && !crate::report_prune::artifact_pruned(
                        artifact,
                        invocation.target_directory.as_deref(),
                    )
                {
                    return None;
                }
                graph.units.extend(units.into_iter().map(str::to_owned));
            }
        }
        graph.valid().then_some(graph)
    }

    fn valid(&self) -> bool {
        self.version == VERSION
            && matches!(self.head.len(), 40 | 64)
            && self.head.bytes().all(|byte| byte.is_ascii_hexdigit())
            && self.run_id.parse::<u64>().is_ok_and(|id| id > 0)
            && hexadecimal_digest(&self.checkout)
            && !self.commands.is_empty()
            && !self.environments.is_empty()
            && !self.units.is_empty()
            && self.commands.iter().all(|hash| hexadecimal_digest(hash))
            && self
                .environments
                .iter()
                .all(|hash| hexadecimal_digest(hash))
            && self.units.iter().all(|hash| is_hash(hash))
    }

    fn bound_to(&self, root: &Path, cache: &Cache, restored: &RestoredUnits) -> bool {
        restored.head.as_deref() == Some(self.head.as_str())
            && checkout_digest(root).as_deref() == Some(self.checkout.as_str())
            && cache.usable_same_lock
            && cache
                .matched_key
                .as_deref()
                .is_some_and(|key| key.ends_with(&format!("-{}-{}", self.head, self.run_id)))
    }

    pub(super) fn classify(&self, invocation: &mut Invocation, restored: &RestoredUnits) {
        if command_digest(invocation).is_none_or(|command| self.commands.contains(&command))
            || environment_digest(invocation)
                .is_none_or(|environment| !self.environments.contains(&environment))
        {
            return;
        }
        for compilation in invocation
            .compilations
            .iter_mut()
            .filter(|event| event.workspace && event.unchanged)
        {
            let mut retained = invocation
                .artifacts
                .iter()
                .filter(|artifact| {
                    !artifact.fresh
                        && PackageIdentity::parse(&artifact.package_id).is_some_and(|package| {
                            package.name == compilation.package
                                && package.version == compilation.version
                                && package
                                    .source
                                    .is_some_and(|source| source.starts_with("path+"))
                        })
                        && !crate::report_prune::artifact_pruned(
                            artifact,
                            invocation.target_directory.as_deref(),
                        )
                })
                .peekable();
            let new_unit = retained.peek().is_some()
                && retained.all(|artifact| {
                    let units = artifact_units(artifact);
                    !units.is_empty()
                        && units.iter().all(|hash| {
                            !self.units.contains(*hash)
                                && !restored.present.contains(*hash)
                                && !restored.missing_input.contains(*hash)
                                && !restored.restored.contains_key(*hash)
                        })
                });
            if new_unit {
                compilation.graph_coverage = GraphCoverage::NewUnit;
            }
        }
    }
}

fn hexadecimal_digest(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn read(path: &Path) -> Option<Graph> {
    let record: Record = super::delta_snapshot::read(path).ok()?;
    (record.graph.valid() && digest(&record.graph).as_deref() == Some(record.digest.as_str()))
        .then_some(record.graph)
}

fn write(path: &Path, graph: Graph) -> Result<(), CiError> {
    let Some(digest) = digest(&graph) else {
        return Ok(());
    };
    let bytes = super::delta_snapshot::encode(&Record { graph, digest })?;
    super::delta_snapshot::replace(path, Some(&bytes))
}

fn regular_target(target: &Path) -> Option<std::path::PathBuf> {
    std::fs::symlink_metadata(target)
        .ok()?
        .is_dir()
        .then(|| target.canonicalize().ok())
        .flatten()
}

pub(super) fn save(
    root: &Path,
    target: &Path,
    invocations: Option<&[Invocation]>,
    saving: bool,
) -> Result<Option<String>, CiError> {
    super::inputs::remove_restored(&target.join(SAVED))?;
    let Some(target) = regular_target(target) else {
        return Ok(None);
    };
    if saving
        && let Some(graph) = invocations.and_then(|records| Graph::capture(root, &target, records))
        && let Err(error) = write(&target.join(SAVED), graph)
    {
        super::inputs::remove_restored(&target.join(SAVED))?;
        return Ok(Some(format!(
            "{error}; producer graph evidence unavailable, future reports will stay strict"
        )));
    }
    Ok(None)
}

pub(super) fn clear_restored(target: &Path) -> Result<(), CiError> {
    super::inputs::remove_restored(&target.join(RESTORED))
}

pub(super) fn restore(root: &Path, target: &Path) -> Result<(), CiError> {
    let Some(target) = regular_target(target) else {
        return Ok(());
    };
    if let Some(graph) = read(&target.join(SAVED))
        && super::restored_units::head(root).as_deref() == Some(graph.head.as_str())
        && write(&target.join(RESTORED), graph).is_err()
    {
        clear_restored(&target)?;
    }
    Ok(())
}

pub(super) fn for_report(
    root: &Path,
    target: &Path,
    cache: &Cache,
    restored: &RestoredUnits,
) -> Option<Graph> {
    let event = std::env::var("GITHUB_EVENT_NAME").ok()?;
    let branch = std::env::var("VELNOR_REPORT_DEFAULT_BRANCH").ok()?;
    if !matches!(event.as_str(), "schedule" | "workflow_dispatch")
        || branch.is_empty()
        || std::env::var("GITHUB_REF").ok()? != format!("refs/heads/{branch}")
    {
        return None;
    }
    let target = regular_target(target)?;
    let graph = read(&target.join(RESTORED))?;
    graph.bound_to(root, cache, restored).then_some(graph)
}
