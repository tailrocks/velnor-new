// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_model::helper_gates::PATCH_CONSUMERS_HELPER;
use velnor_model::{
    CompileInputs, DenyChecks, DenyLane, HOMEBREW_CONFIG_PATH, HelperRelease, InputOwner,
    JOB_AUTHORITY_CONFIG_PATH, MISE_VERSION_PATH, PackageName, PolicyTools, RELEASE_CONFIG_PATH,
    RELEASE_PLZ_FILE, RepoFacts, RepoPath, RepoView, RepositoryIdentity, RootSlug, RustCiConfig,
    RustRoot, ToolPins, WORKFLOWS_CONFIG_PATH,
};

use crate::config::{CONFIG_PATH, excluded};
use crate::config_ci::parse;
use crate::detect_checks::{check_build_targets, check_nextest_harnesses, check_setup_files};
use crate::embedded::{add_embedded_inputs, is_rust_source, locked_inputs};
use crate::error::{DetectError, Reason};
use crate::helper_registry;
use crate::lock::{LOCK_PATH, parse_lock};
use crate::mise::{MISE_CONFIGS, MISE_LOCK};
use crate::policy::{deny_configs, policy_tools};
use crate::private_sources::{private_suggestion, refuse_locked_credentials};
use crate::reads::INPUTS_LOCK;
use crate::roots::{CARGO_LOCK, is_cargo_config, is_cargo_lock, rust_roots};
use crate::timings::{TIMINGS_PATH, usable_timings};
use crate::toolchain::{TOOLCHAIN_PLAIN, TOOLCHAIN_TOML, toolchain};
use crate::unowned::unowned;
use crate::weaken::{is_nextest_config, weakenings};

pub(crate) const HELPER_PACKAGE: &str = "velnor-ci";
pub(crate) const GENERATOR_PACKAGE: &str = "velnor-gen";
const CARGO_MANIFEST: &str = "Cargo.toml";

#[must_use]
pub fn wanted_files(tracked: &BTreeSet<RepoPath>) -> Vec<RepoPath> {
    [
        CONFIG_PATH,
        RELEASE_CONFIG_PATH,
        HOMEBREW_CONFIG_PATH,
        WORKFLOWS_CONFIG_PATH,
        JOB_AUTHORITY_CONFIG_PATH,
        MISE_VERSION_PATH,
        LOCK_PATH,
        INPUTS_LOCK,
        crate::generator_lock::EXTERNALS,
        crate::plan::preflight::CONFIG_PATH,
        TIMINGS_PATH,
        RepoPath::from_static(".velnor/image-sysroot.lock"),
        MISE_LOCK,
        TOOLCHAIN_PLAIN,
        TOOLCHAIN_TOML,
    ]
    .into_iter()
    .chain(MISE_CONFIGS.iter().cloned())
    .filter(|path| tracked.contains(path))
    .chain(
        tracked
            .iter()
            .filter(|path| {
                is_cargo_config(path)
                    || is_nextest_config(path)
                    || is_cargo_lock(path)
                    || is_rust_source(path)
            })
            .cloned(),
    )
    .chain(
        tracked
            .iter()
            .filter(|path| is_nested_toolchain(path))
            .cloned(),
    )
    .chain(
        tracked
            .iter()
            .filter(|path| is_release_plz_config(path))
            .cloned(),
    )
    .chain(
        tracked
            .iter()
            .filter(|path| is_workflow_file(path))
            .cloned(),
    )
    .chain(
        tracked
            .iter()
            .filter(|path| crate::ansible::is_layout_file(path))
            .cloned(),
    )
    .chain(tracked.iter().filter(|path| is_dockerfile(path)).cloned())
    .collect()
}

fn is_dockerfile(path: &RepoPath) -> bool {
    path.as_str().rsplit('/').next().is_some_and(|name| {
        name == "Dockerfile" || name.starts_with("Dockerfile.") || name.ends_with(".Dockerfile")
    })
}

fn is_nested_toolchain(path: &RepoPath) -> bool {
    path.as_str().rsplit_once('/').is_some_and(|(_, name)| {
        name == TOOLCHAIN_PLAIN.as_str() || name == TOOLCHAIN_TOML.as_str()
    })
}

fn is_workflow_file(path: &RepoPath) -> bool {
    path.as_str()
        .strip_prefix(".github/workflows/")
        .is_some_and(|name| {
            !name.contains('/')
                && std::path::Path::new(name)
                    .extension()
                    .is_some_and(|ext| ext == "yml" || ext == "yaml")
        })
}

fn is_release_plz_config(path: &RepoPath) -> bool {
    path.as_str().rsplit('/').next() == Some(RELEASE_PLZ_FILE)
}

pub fn metadata_roots(view: &RepoView) -> Result<Vec<RepoPath>, DetectError> {
    let config = config(view)?;
    let mut manifests: Vec<RepoPath> = tracked_manifests(&view.tracked_paths)
        .filter(|manifest| !manifest.in_samples() && !excluded(&config, manifest))
        .cloned()
        .collect();
    manifests.sort_by_key(|manifest| (manifest.as_str().matches('/').count(), manifest.clone()));
    Ok(manifests)
}

pub fn detect(view: &RepoView) -> Result<RepoFacts, DetectError> {
    let config = config(view)?;
    let helper = view
        .files
        .get(&LOCK_PATH)
        .map(|bytes| {
            parse_lock(bytes)
                .map_err(|error| DetectError::invalid(&LOCK_PATH, Reason::HelperLock(error)))
        })
        .transpose()?;
    let discovery = rust_roots(
        view,
        &config,
        helper
            .as_ref()
            .is_some_and(|helper| helper.version().at_least(PATCH_CONSUMERS_HELPER)),
    )?;
    let rust_roots = discovery.roots;
    let targets = discovery.targets;
    let local_patches = discovery.local_patches;
    let unowned = unowned(view, &rust_roots, &targets);
    let mut slugs = BTreeMap::new();
    for root in &rust_roots {
        if let Some(first) = slugs.insert(RootSlug::of(&root.manifest), &root.manifest) {
            return Err(DetectError::SameSlug {
                first: first.clone(),
                second: root.manifest.clone(),
            });
        }
    }
    let mut compile_inputs = locked_inputs(view)?;
    let inputs_lock_identified = view
        .files
        .get(&INPUTS_LOCK)
        .is_some_and(|bytes| crate::reads::lock_is_identified(bytes));
    validate_detect_configuration(view, &config, &rust_roots, &compile_inputs, helper.as_ref())?;
    add_embedded_inputs(&mut compile_inputs, view, &rust_roots, &unowned, &config);
    let toolchain = toolchain(&view.files)?;
    let tools = pinned_tools(view, &config, &rust_roots)?;
    check_setup_files(view, &rust_roots)?;
    check_build_targets(view, &config, &rust_roots, toolchain.as_ref(), &tools)?;
    crate::groups::check_helper(&config, helper.as_ref())?;
    refuse_locked_credentials(view, &config, &rust_roots)?;
    crate::public_advice::check(view, &config, &rust_roots)?;
    let (timings, timings_notes) = usable_timings(view.files.get(&TIMINGS_PATH), &rust_roots);
    let deny_configs = deny_configs(view, &rust_roots);
    let lane = config
        .policy
        .as_ref()
        .map_or(DenyLane::Auto, |policy| policy.deny);
    let checks = config
        .policy
        .as_ref()
        .and_then(|policy| policy.deny_checks.as_deref())
        .map_or(DenyChecks::ALL, DenyChecks::of);
    let policy = policy_tools(view, &deny_configs, config.runner.as_str(), lane, checks)?;
    refuse_gate_without_lane(&config, policy)?;
    let weakenings = weakenings(&view.files, &rust_roots);
    let private_sources = crate::config_cache::private_sources(view, &rust_roots, &config)?;
    let repository = repository_identity(view, &config)?;
    let preflight = view
        .tracked_paths
        .contains(&crate::plan::preflight::CONFIG_PATH);
    Ok(RepoFacts {
        preflight,
        generator_unmodelled: crate::generator_sources::unmodelled(view, &rust_roots, &unowned),
        policy,
        deny_configs,
        repository,
        timings,
        timings_notes,
        private_base_caches: config.private_sources.is_some()
            && crate::private_sources::private_cause(view, &config, &rust_roots).is_some()
            && crate::private_sources::only_private_git(view, &rust_roots, helper.as_ref()),
        private_sources,
        private_suggestion: private_suggestion(view, &config, &rust_roots),
        local_patches,
        weakenings,
        rust_roots,
        toolchain,
        tools,
        config,
        helper,
        compile_inputs,
        inputs_lock_identified,
        unowned,
    })
}

fn validate_detect_configuration(
    view: &RepoView,
    config: &RustCiConfig,
    rust_roots: &[RustRoot],
    compile_inputs: &CompileInputs,
    helper: Option<&HelperRelease>,
) -> Result<(), DetectError> {
    let named = config.inputs.iter().flat_map(|input| &input.packages);
    if let Some(package) = unknown_package(rust_roots, named) {
        return Err(DetectError::invalid(
            &CONFIG_PATH,
            Reason::UnknownInputPackage(package),
        ));
    }
    if let Some(package) = unknown_owner(rust_roots, compile_inputs.values().flatten()) {
        return Err(DetectError::invalid(
            &INPUTS_LOCK,
            Reason::UnknownLockedPackage(package),
        ));
    }
    check_nextest_harnesses(config, rust_roots)?;
    crate::detect_checks::check_packages(config, rust_roots)?;
    crate::config_test_groups::check_tests(config, rust_roots)?;
    crate::groups::check(view, config, rust_roots)?;
    crate::groups::check_shape(config)?;
    crate::config_test_lane::check(config, rust_roots)?;
    crate::config_os::check(config)?;
    crate::config_workspace_features::check(view, config, rust_roots)?;
    crate::config_root_timeouts::check(config, rust_roots)?;
    crate::config_check_configurations::check(view, config, rust_roots, helper)?;
    Ok(())
}

fn pinned_tools(
    view: &RepoView,
    config: &RustCiConfig,
    rust_roots: &[RustRoot],
) -> Result<ToolPins, DetectError> {
    if rust_roots.is_empty() && config.lint.is_empty() {
        Ok(ToolPins {
            lockfile_disabled: Vec::new(),
            configs: Vec::new(),
            locked_file: false,
            tools: BTreeMap::new(),
        })
    } else {
        crate::config_lint::pinned_tools(view, config)
    }
}

fn refuse_gate_without_lane(config: &RustCiConfig, policy: PolicyTools) -> Result<(), DetectError> {
    if config
        .policy
        .as_ref()
        .is_some_and(|table| table.gate_on_plan)
        && !(policy.deny || policy.machete)
    {
        return Err(DetectError::invalid(
            &CONFIG_PATH,
            Reason::PolicyGateWithoutLane,
        ));
    }
    Ok(())
}

fn repository_identity(view: &RepoView, config: &RustCiConfig) -> Result<String, DetectError> {
    let hashed = config.full_run.is_hashed();
    match &view.repository {
        RepositoryIdentity::Named(name) if hashed => Ok(name.clone()),
        RepositoryIdentity::Unhosted if hashed => Err(DetectError::UnhostedOrigin),
        _ => Ok(String::new()),
    }
}

fn unknown_package<'p>(
    roots: &[RustRoot],
    mut packages: impl Iterator<Item = &'p PackageName>,
) -> Option<String> {
    packages
        .find(|package| {
            !roots
                .iter()
                .flat_map(|root| &root.members)
                .any(|member| member.name == **package)
        })
        .map(ToString::to_string)
}

fn unknown_owner<'p>(
    roots: &[RustRoot],
    mut owners: impl Iterator<Item = &'p InputOwner>,
) -> Option<String> {
    owners
        .find(|owner| {
            !roots
                .iter()
                .flat_map(|root| &root.members)
                .any(|member| owner.is(&member.name, &member.manifest))
        })
        .map(|owner| match &owner.manifest {
            Some(manifest) => format!("{} ({manifest})", owner.name),
            None => owner.name.to_string(),
        })
}

pub(crate) fn config(view: &RepoView) -> Result<RustCiConfig, DetectError> {
    let runners = crate::lock::release_runners_of(view);
    let mut config = view.files.get(&CONFIG_PATH).map_or_else(
        || Ok(RustCiConfig::default_for(runners)),
        |bytes| parse(bytes, runners),
    )?;
    helper_registry::add_helper_gates(view, &mut config)?;
    let manifests: Vec<&RepoPath> = tracked_manifests(&view.tracked_paths).collect();
    match config
        .exclude
        .iter()
        .find(|entry| !manifests.iter().any(|manifest| entry.matches(manifest)))
    {
        Some(entry) => Err(DetectError::invalid(
            &CONFIG_PATH,
            Reason::UnmatchedExclude(entry.clone()),
        )),
        None => Ok(config),
    }
}

#[must_use]
pub fn cargo_files(tracked: &BTreeSet<RepoPath>) -> Vec<RepoPath> {
    tracked
        .iter()
        .filter(|path| is_named(path, CARGO_MANIFEST) || is_named(path, CARGO_LOCK.as_str()))
        .cloned()
        .collect()
}

#[must_use]
pub fn manifests(tracked: &BTreeSet<RepoPath>) -> Vec<RepoPath> {
    tracked_manifests(tracked).cloned().collect()
}

pub(crate) fn tracked_manifests(tracked: &BTreeSet<RepoPath>) -> impl Iterator<Item = &RepoPath> {
    tracked.iter().filter(|path| is_named(path, CARGO_MANIFEST))
}

fn is_named(path: &RepoPath, name: &str) -> bool {
    path.as_str() == name
        || path
            .as_str()
            .strip_suffix(name)
            .is_some_and(|rest| rest.ends_with('/'))
}
