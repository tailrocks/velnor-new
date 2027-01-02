// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    BUILD_TESTS_STEP, CargoCommand, FilterRef, Job, LINT_STEP, LaneFeatures, RepoPath, StepKind,
    TEST_STEP, TargetKind, TargetName, WorkflowPlan,
};

use crate::cargo_features::NO_TESTS_PASS;
use crate::cargo_path::{manifest_flag, nextest_archive, test_target};
pub(crate) use crate::cargo_target::{hoist_target_dir, target_dir_env};
use crate::gate::CACHE_DEBUG_ON;
use crate::rules::{RenderedStep, Value};
use crate::steps::{RUN, RUN_DOCTESTS};

const FINGERPRINT_LOG: &str =
    "cargo::compiler::fingerprint=info,cargo::core::compiler::fingerprint=info";
pub(crate) const DOC_RUN: &str =
    "cargo doc --workspace --no-deps --locked --config 'build.rustdocflags=[\"-D\",\"warnings\"]'";

#[derive(Clone, Copy)]
pub(crate) struct CargoLane {
    pub(crate) artifacts: ArtifactFormat,
    pub(crate) cache_debug: bool,
    pub(crate) offline: bool,
    pub(crate) literal_roots: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum ArtifactFormat {
    Disabled,
    CargoOnly,
    All,
}

impl ArtifactFormat {
    const fn cargo(self) -> &'static str {
        match self {
            Self::Disabled => "",
            Self::CargoOnly | Self::All => " --message-format=json-render-diagnostics",
        }
    }

    fn flags(self, workspace: &LaneFeatures) -> (String, String) {
        let flags = lane_flags(workspace);
        (
            format!("{}{flags}", self.cargo()),
            format!("{}{flags}", self.nextest()),
        )
    }

    const fn nextest(self) -> &'static str {
        match self {
            Self::Disabled | Self::CargoOnly => "",
            Self::All => " --cargo-message-format=json-render-diagnostics",
        }
    }
}

pub(crate) fn cargo_lane(job: &Job, plan: &WorkflowPlan) -> CargoLane {
    let artifacts = job
        .steps
        .iter()
        .find_map(|step| match step.kind {
            StepKind::ReportCaches {
                nextest_artifacts, ..
            } => Some(if nextest_artifacts {
                ArtifactFormat::All
            } else {
                ArtifactFormat::CargoOnly
            }),
            _ => None,
        })
        .unwrap_or(ArtifactFormat::Disabled);
    CargoLane {
        artifacts,
        cache_debug: job
            .steps
            .iter()
            .any(|step| step.kind == StepKind::UploadCargoLog),
        offline: job
            .steps
            .iter()
            .any(|step| matches!(step.kind, StepKind::PrivateFetch { .. })),
        literal_roots: crate::source_roots::literal_roots(job, plan),
    }
}

pub(crate) fn cargo_step(
    command: &CargoCommand,
    manifest: Option<&RepoPath>,
    workspace: &LaneFeatures,
    audit: bool,
    lane: CargoLane,
    test_id: Option<String>,
) -> RenderedStep {
    let (name, run, env) = cargo_command(command, lane.artifacts, manifest, workspace);
    let run = if lane.offline {
        run.replacen(" --locked", " --locked --offline", 1)
    } else {
        run
    };
    let prefix = if matches!(command, CargoCommand::Doctest) {
        RUN_DOCTESTS
    } else {
        RUN
    };
    RenderedStep {
        name,
        id: test_id,
        env: env
            .into_iter()
            .chain(lane.cache_debug.then(cache_debug_env))
            .chain(lane.offline.then(offline_env))
            .collect(),
        run: Some(format!(
            "{prefix} {}{run}",
            inventory_prefix(command, audit)
        )),
        ..RenderedStep::configured()
    }
}

fn cargo_command(
    command: &CargoCommand,
    artifacts: ArtifactFormat,
    manifest: Option<&RepoPath>,
    workspace: &LaneFeatures,
) -> (String, String, Vec<(String, Value)>) {
    let (cargo, nextest) = artifacts.flags(workspace);
    let (cargo, nextest) = (cargo.as_str(), nextest.as_str());
    let path = manifest_flag(manifest);
    match command {
        CargoCommand::FmtCheck => unit("Format", format!("cargo-fmt{path} --all --check")),
        CargoCommand::Clippy { extra } => clippy(cargo, extra, &path),
        CargoCommand::ClippyFeatures { features } => {
            crate::cargo_features::clippy_features(cargo, features)
        }
        CargoCommand::NextestBuild => nextest_build(nextest, &path),
        CargoCommand::NextestRun {
            filter,
            ci_profile,
            ci_default_filter,
        } => nextest_run(
            &format!("--workspace --locked{nextest}"),
            filter,
            (*ci_profile, *ci_default_filter),
            NO_TESTS_PASS,
            &path,
        ),
        CargoCommand::NextestFeatures {
            features,
            filter,
            ci_profile,
            ci_default_filter,
            ..
        } => crate::cargo_features::nextest_features(
            nextest,
            features,
            filter,
            (*ci_profile, *ci_default_filter),
        ),
        CargoCommand::LaneGuard {
            features,
            filter,
            exclusive,
            except,
            ..
        } => crate::cargo_features::lane_guard(features, filter, *exclusive, except, workspace),
        CargoCommand::NextestRunArchive {
            file,
            filter,
            threads,
            partition,
            ci_profile,
            ci_default_filter,
            no_tests,
        } => nextest_run(
            &archive_scope(file, *threads, *partition),
            filter,
            (*ci_profile, *ci_default_filter),
            no_tests.flag(),
            &path,
        ),
        CargoCommand::NextestArchive { file } => nextest_archive(nextest, file, &path),
        CargoCommand::TestTarget {
            package,
            target,
            kind,
            features,
        } => test_target(cargo, package, target, *kind, features, &path),
        CargoCommand::Doctest => unit(
            "Doctests",
            format!("cargo test{path} --doc --workspace --locked{cargo}"),
        ),
        CargoCommand::Doc => unit(
            "Documentation",
            format!(
                "cargo doc{path} --workspace --no-deps --locked --config 'build.rustdocflags=[\"-D\",\"warnings\"]'{cargo}"
            ),
        ),
        CargoCommand::DocFeatures { features } => {
            crate::cargo_features::doc_features(cargo, features)
        }
        CargoCommand::CheckAlone { package } => unit(
            format!("Check {package} alone"),
            format!("cargo check{path} -p {package} --locked{cargo}"),
        ),
        CargoCommand::BuildBinary { package, binary } => unit(
            format!("Build {package}"),
            format!("cargo build{path} -p {package} --bin {binary} --locked{cargo}"),
        ),
        CargoCommand::BuildAll => unit(
            "Build every target",
            format!("cargo build{path} --workspace --all-targets --locked{cargo}"),
        ),
        CargoCommand::Deny {
            manifest,
            config,
            checks,
        } => crate::lint_steps::deny(manifest, config.as_ref(), checks.as_deref()),
        CargoCommand::Machete => unit("Unused dependencies", "cargo machete".to_owned()),
    }
}

fn unit(name: impl Into<String>, run: String) -> (String, String, Vec<(String, Value)>) {
    (name.into(), run, Vec::new())
}

fn inventory_prefix(command: &CargoCommand, audit: bool) -> &'static str {
    if audit
        && !matches!(
            command,
            CargoCommand::FmtCheck
                | CargoCommand::Deny { .. }
                | CargoCommand::Machete
                | CargoCommand::NextestRunArchive { .. }
                | CargoCommand::LaneGuard { .. }
        )
    {
        "velnor-ci inputs build -- "
    } else {
        ""
    }
}

pub(crate) fn clippy(
    cargo: &str,
    extra: &[String],
    path: &str,
) -> (String, String, Vec<(String, Value)>) {
    (
        LINT_STEP.into(),
        [format!(
            "cargo-clippy clippy{path} --workspace --all-targets --locked{cargo} -- -D warnings"
        )]
        .into_iter()
        .chain(extra.iter().cloned())
        .collect::<Vec<_>>()
        .join(" "),
        vec![],
    )
}

pub(crate) fn cargo_fetch(lane: CargoLane) -> RenderedStep {
    let offline = if lane.offline { " --offline" } else { "" };
    RenderedStep {
        env: lane
            .cache_debug
            .then(cache_debug_env)
            .into_iter()
            .chain(lane.offline.then(offline_env))
            .collect(),
        run: Some(format!("{RUN} cargo fetch --locked{offline}")),
        ..RenderedStep::configured()
    }
}

pub(crate) fn offline_env() -> (String, Value) {
    (
        "CARGO_NET_OFFLINE".to_owned(),
        Value::Text("true".to_owned()),
    )
}

pub(crate) fn cache_debug_env() -> (String, Value) {
    (
        "CARGO_LOG".to_owned(),
        Value::Expr(format!(
            "${{{{ {CACHE_DEBUG_ON} && '{FINGERPRINT_LOG}' || '' }}}}"
        )),
    )
}

fn nextest_build(format: &str, path: &str) -> (String, String, Vec<(String, Value)>) {
    (
        BUILD_TESTS_STEP.into(),
        format!(
            "cargo-nextest nextest run{path} --workspace --locked{format} --ignore-default-filter --no-run"
        ),
        vec![],
    )
}

pub(crate) fn nextest_run(
    scope: &str,
    filter: &FilterRef,
    (ci_profile, ci_default_filter): (bool, bool),
    no_tests: &str,
    path: &str,
) -> (String, String, Vec<(String, Value)>) {
    let profile = if ci_profile { " --profile ci" } else { "" };
    // V7: `[profile.ci]` with a `default-filter` is honored; the filter only applies to
    // the `ci` profile, so every other profile still ignores it.
    let ignore = if ci_profile && ci_default_filter {
        ""
    } else {
        " --ignore-default-filter"
    };
    (
        TEST_STEP.into(),
        format!(
            "cargo-nextest nextest run{path} {scope}{profile} --no-fail-fast{ignore} --status-level pass -E \"{}\" --no-tests={no_tests}",
            nextest_filter(filter)
        ),
        vec![],
    )
}

fn archive_scope(file: &RepoPath, threads: Option<u16>, partition: Option<(u16, u16)>) -> String {
    let threads = threads.map_or_else(String::new, |count| format!(" --test-threads {count}"));
    let partition = partition.map_or_else(String::new, |(index, count)| {
        format!(" --partition hash:{index}/{count}")
    });
    format!(
        "--archive-file '{}' --extract-to . --extract-overwrite --workspace-remap .{threads}{partition}",
        file.as_str().replace('\'', "'\\''")
    )
}

fn nextest_filter(filter: &FilterRef) -> String {
    match filter {
        FilterRef::All => "$TEST_FILTER".to_owned(),
        FilterRef::AllExcept(binaries) => without_binaries("($TEST_FILTER)".to_owned(), binaries),
        FilterRef::Expr { expr, except } => crate::cargo_features::expr(expr, except),
        FilterRef::Excluding { base, lanes } => {
            lanes.iter().fold(nextest_filter(base), |text, lane| {
                format!("({text}) and not ({lane})")
            })
        }
        FilterRef::Group {
            include,
            exclude,
            except,
        } => {
            let selected = include
                .iter()
                .fold("($TEST_FILTER)".to_owned(), |text, expr| {
                    format!("({text} and ({expr}))")
                });
            let owned = exclude
                .iter()
                .fold(selected, |text, expr| format!("({text} and not ({expr}))"));
            without_binaries(owned, except)
        }
    }
}

pub(crate) fn without_binaries(base: String, binaries: &[String]) -> String {
    binaries
        .iter()
        .fold(base, |text, id| format!("{text} - binary_id(={id})"))
}

pub(crate) fn lane_flags(features: &LaneFeatures) -> String {
    let all = if features.all { " --all-features" } else { "" };
    let no_default = if features.no_default {
        " --no-default-features"
    } else {
        ""
    };
    format!("{all}{no_default}{}", feature_flag(&features.names))
}

pub(crate) fn feature_flag(features: &[String]) -> String {
    if features.is_empty() {
        String::new()
    } else {
        format!(
            " --features '{}'",
            features.join(",").replace('\'', "'\\''")
        )
    }
}

pub(crate) fn test_selector(kind: TargetKind, target: &TargetName) -> String {
    match kind {
        TargetKind::Lib | TargetKind::ProcMacro => "--lib".to_owned(),
        TargetKind::Bin => format!("--bin={target}"),
        TargetKind::Bench => format!("--bench={target}"),
        TargetKind::Example => format!("--example={target}"),
        TargetKind::Test | TargetKind::BuildScript => format!("--test={target}"),
    }
}

pub(crate) fn reports_tests(command: &CargoCommand) -> bool {
    command.reports_tests()
}
