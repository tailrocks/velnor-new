// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_model::{
    DenyChecks, DenyLane, InputOwner, JOB_AUTHORITY_CONFIG_PATH, MISE_VERSION_PATH, PackageName,
    PolicyTools, RELEASE_CONFIG_PATH, RELEASE_PLZ_FILE, RepoFacts, RepoPath, RepoView,
    RepositoryIdentity, RootSlug, RustCiConfig, RustRoot, ToolPins, WORKFLOWS_CONFIG_PATH,
};

use crate::config::{CONFIG_PATH, excluded, parse};
use crate::detect_checks::{check_build_targets, check_nextest_harnesses, check_setup_files};
use crate::embedded::is_rust_source;
use crate::error::{DetectError, Reason};
use crate::lock::{LOCK_PATH, parse_lock};
use crate::mise::{MISE_CONFIGS, MISE_LOCK};
use crate::policy::{deny_configs, policy_tools};
use crate::private_sources::{private_suggestion, refuse_locked_credentials};
use crate::reads::INPUTS_LOCK;
use crate::roots::{CARGO_LOCK, RootDiscovery, is_cargo_config, is_cargo_lock, rust_roots};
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
        WORKFLOWS_CONFIG_PATH,
        JOB_AUTHORITY_CONFIG_PATH,
        MISE_VERSION_PATH,
        LOCK_PATH,
        INPUTS_LOCK,
        crate::generator_lock::EXTERNALS,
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
    let helper = helper_release(view)?;
    let RootDiscovery {
        roots: rust_roots,
        targets,
        local_patches,
    } = rust_roots(
        view,
        &config,
        crate::roots::patch_consumers_enabled(helper.as_ref()),
    )?;
    let unowned = unowned(view, &rust_roots, &targets, &local_patches);
    let local_inputs =
        crate::local_inputs::local_inputs(view, &rust_roots, &unowned, &local_patches);
    check_root_slugs(&rust_roots)?;
    let compile_inputs = crate::embedded::locked_and_embedded(view, &rust_roots, &config)?;
    let inputs_lock_identified = view
        .files
        .get(&INPUTS_LOCK)
        .is_some_and(|bytes| crate::reads::lock_is_identified(bytes));
    let named = config.inputs.iter().flat_map(|input| &input.packages);
    if let Some(package) = unknown_package(&rust_roots, named) {
        return Err(DetectError::invalid(
            &CONFIG_PATH,
            Reason::UnknownInputPackage(package),
        ));
    }
    if let Some(package) = unknown_owner(&rust_roots, compile_inputs.values().flatten()) {
        return Err(DetectError::invalid(
            &INPUTS_LOCK,
            Reason::UnknownLockedPackage(package),
        ));
    }
    check_nextest_harnesses(&config, &rust_roots)?;
    crate::detect_checks::check_packages(&config, &rust_roots)?;
    crate::config_test_groups::check_tests(&config, &rust_roots)?;
    crate::groups::check(view, &config, &rust_roots)?;
    crate::groups::check_shape(&config)?;
    crate::config_test_lane::check(&config, &rust_roots)?;
    crate::config_workspace_features::check(view, &config, &rust_roots)?;
    crate::config_root_timeouts::check(&config, &rust_roots)?;
    crate::config_check_configurations::check(view, &config, &rust_roots, helper.as_ref())?;
    let toolchain = toolchain(&view.files)?;
    let tools = if rust_roots.is_empty() && config.lint.is_empty() {
        ToolPins {
            configs: Vec::new(),
            locked_file: false,
            tools: BTreeMap::new(),
        }
    } else {
        crate::config_lint::pinned_tools(view, &config)?
    };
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
    let target_sources = crate::embedded::modeled_target_sources(view, &rust_roots, &unowned)
        .into_iter()
        .filter(|path| !is_rust_source(path))
        .collect();
    Ok(RepoFacts {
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
        weakenings,
        rust_roots,
        toolchain,
        tools,
        config,
        helper,
        compile_inputs,
        inputs_lock_identified,
        local_patches,
        local_inputs,
        target_sources,
        unowned,
    })
}

fn helper_release(view: &RepoView) -> Result<Option<velnor_model::HelperRelease>, DetectError> {
    view.files
        .get(&LOCK_PATH)
        .map(|bytes| {
            parse_lock(bytes)
                .map_err(|error| DetectError::invalid(&LOCK_PATH, Reason::HelperLock(error)))
        })
        .transpose()
}

fn check_root_slugs(roots: &[RustRoot]) -> Result<(), DetectError> {
    let mut slugs = BTreeMap::new();
    for root in roots {
        if let Some(first) = slugs.insert(RootSlug::of(&root.manifest), &root.manifest) {
            return Err(DetectError::SameSlug {
                first: first.clone(),
                second: root.manifest.clone(),
            });
        }
    }
    Ok(())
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
    let config = view
        .files
        .get(&CONFIG_PATH)
        .map_or_else(|| Ok(RustCiConfig::default()), |bytes| parse(bytes))?;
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

fn tracked_manifests(tracked: &BTreeSet<RepoPath>) -> impl Iterator<Item = &RepoPath> {
    tracked.iter().filter(|path| is_named(path, CARGO_MANIFEST))
}

fn is_named(path: &RepoPath, name: &str) -> bool {
    path.as_str() == name
        || path
            .as_str()
            .strip_suffix(name)
            .is_some_and(|rest| rest.ends_with('/'))
}
