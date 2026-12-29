// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};
use velnor_model::helper_gates::{MACHO_HELPER, VERSION_GROUPS_HELPER};

use crate::workflow_triggers::{WorkflowFacts, workflow_facts};
use velnor_model::{
    HelperRelease, MiseBinary, PREVIEW_WORKFLOW_PATH, Platform, RELEASE_CONFIG_PATH,
    RELEASE_PLZ_FILE, RepoFacts, RepoPath, RepoView, TargetKind,
};
use velnor_release::{
    ReleaseFiles, ReleasePlan, ReleaseRunners, check_publish_budget, ruleset_drift, ruleset_json,
};
use velnor_render::{Owner, owner_of, render_release_with_mise, trusted_release_steps};
use velnor_rust::{
    MISE_CONFIGS, MISE_LOCK, reject_release_credential_hooks, reject_release_mise_wrappers,
};

use crate::{GenerateError, Generated};

pub(crate) const RELEASE_PREFLIGHT_APP_FLOOR: (u64, u64, u64) = (0, 1, 143);

pub(crate) fn release_runners(helper: &HelperRelease) -> ReleaseRunners {
    velnor_rust::release_runners_for(helper)
}

fn check_macho_helper(
    plan: &ReleasePlan,
    helper: &HelperRelease,
    private_sources: bool,
) -> Result<(), GenerateError> {
    let targets = || {
        plan.binaries
            .iter()
            .flat_map(|binary| binary.platforms.iter().map(move |target| (binary, *target)))
    };
    if targets().any(|(binary, target)| binary.needs_macos_helper(target))
        && !helper.version().at_least(MACHO_HELPER)
    {
        return Err(GenerateError::MachoHelperTooOld(helper.version().clone()));
    }
    if targets().any(|(binary, target)| {
        binary.on_macos_runner(target) && (binary.needs_macos_helper(target) || private_sources)
    }) && !helper.digests().contains_key(&Platform::MacosArm64)
    {
        return Err(GenerateError::MacosRunnerHelperMissing);
    }
    Ok(())
}

pub(crate) fn release_workflow(
    view: &RepoView,
    facts: &RepoFacts,
    helper: &HelperRelease,
    generated: &BTreeMap<RepoPath, String>,
    mise: Option<&MiseBinary>,
) -> Result<Generated, GenerateError> {
    if !view.files.contains_key(&RELEASE_CONFIG_PATH) {
        return Ok(Generated::default());
    }
    if facts
        .toolchain
        .as_ref()
        .is_some_and(|toolchain| toolchain.path.is_some())
    {
        return Err(GenerateError::ReleaseToolchainPath);
    }
    let reality = Reality { facts, generated };
    let files = release_files(view, Some(&reality), release_runners(helper))?;
    let plan = read_plan(&files)?;
    if plan.preview.is_some() && generated.contains_key(&PREVIEW_WORKFLOW_PATH) {
        return Err(GenerateError::PreviewWorkflowTaken);
    }
    if plan.zigbuild_tools.is_some() && !facts.config.images.is_empty() {
        return Err(GenerateError::ZigbuildTaskWithImages);
    }
    let lock = view.files.get(&MISE_LOCK).map_or(&[][..], Vec::as_slice);
    crate::zigbuild::check_release_tools(facts, &plan, lock)?;
    let tools = plan
        .build_tools(&facts.tools, &files.mise_lock)
        .map_err(GenerateError::Release)?;
    check_publish_budget(&plan.roots).map_err(GenerateError::Release)?;
    let grouped = plan
        .roots
        .iter()
        .any(|root| !root.version_groups.is_empty());
    if grouped && !helper.version().at_least(VERSION_GROUPS_HELPER) {
        return Err(GenerateError::VersionGroupsHelperTooOld(
            helper.version().clone(),
        ));
    }
    check_macho_helper(&plan, helper, facts.config.private_sources.is_some())?;
    if plan.runs_release_plz()
        && !helper
            .version()
            .at_least_version(RELEASE_PREFLIGHT_APP_FLOOR)
    {
        return Err(GenerateError::PreflightAppHelperTooOld(
            helper.version().clone(),
        ));
    }
    reject_release_mise_wrappers(view)?;
    for root in &plan.roots {
        let manifest = if root.root == "." {
            "Cargo.toml".to_owned()
        } else {
            format!("{}/Cargo.toml", root.root)
        };
        if let Some(detected) = facts
            .rust_roots
            .iter()
            .find(|detected| detected.manifest.as_str() == manifest)
        {
            reject_release_credential_hooks(view, &detected.manifest)?;
        }
    }
    if facts.config.self_hosted_pools().is_some() {
        crate::self_hosted::require_no_written_label(
            plan.checks
                .iter()
                .filter_map(|check| Some(("checks.runs_on", check.runs_on.as_deref()?)))
                .chain(
                    plan.assets
                        .iter()
                        .map(|asset| ("assets.runs_on", asset.runs_on.as_str())),
                ),
        )?;
    }
    require_gate_free(facts, &plan)?;
    let syntax = facts.config.lint_syntax();
    let files = render_release_with_mise(
        &plan,
        helper,
        &facts.config.default_branch,
        facts.config.private_sources.as_ref(),
        (mise, facts.config.self_hosted_pools()),
        tools.as_ref(),
        syntax,
    )
    .map_err(GenerateError::Rules)?;
    let trusted = trusted_release_steps(
        &plan,
        helper,
        facts.config.private_sources.as_ref(),
        mise,
        tools.as_ref(),
        syntax,
    )
    .map_err(GenerateError::Rules)?;
    Ok(Generated {
        files,
        notes: Vec::new(),
        trusted: BTreeMap::from([(velnor_model::RELEASE_WORKFLOW_PATH, trusted)]),
    })
}

fn require_gate_free(facts: &RepoFacts, plan: &ReleasePlan) -> Result<(), GenerateError> {
    let gate = facts.config.gate_runner.as_str();
    let on_gate = plan
        .checks
        .iter()
        .filter_map(|check| check.runs_on.as_deref())
        .chain(plan.assets.iter().map(|asset| asset.runs_on.as_str()))
        .find(|label| facts.config.gate_declared() && label.eq_ignore_ascii_case(gate));
    match on_gate {
        Some(label) => Err(GenerateError::GateRunnerRunsReleaseCheck(label.to_owned())),
        None => Ok(()),
    }
}

fn read_plan(files: &ReleaseFiles) -> Result<ReleasePlan, GenerateError> {
    let plan = ReleasePlan::read(files).map_err(GenerateError::Release)?;
    plan.refuse_roots_below_git_root()
        .map_err(GenerateError::Release)?;
    Ok(plan)
}

pub fn release_ruleset(view: &RepoView) -> Result<String, GenerateError> {
    if !view.files.contains_key(&RELEASE_CONFIG_PATH) {
        return Err(GenerateError::NoReleaseConfig);
    }
    let plan = read_plan(&release_files(
        view,
        None,
        velnor_rust::release_runners_of(view),
    )?)?;
    ruleset_json(&plan).map_err(|error| GenerateError::RulesetNeedsDefaultApp { slug: error.slug })
}

pub fn release_ruleset_drift(view: &RepoView, live: &str) -> Result<Vec<String>, GenerateError> {
    if !view.files.contains_key(&RELEASE_CONFIG_PATH) {
        return Err(GenerateError::NoReleaseConfig);
    }
    let plan = read_plan(&release_files(
        view,
        None,
        velnor_rust::release_runners_of(view),
    )?)?;
    ruleset_drift(&plan, live)
        .map_err(|error| GenerateError::RulesetNeedsDefaultApp { slug: error.slug })
}

struct Reality<'a> {
    facts: &'a RepoFacts,
    generated: &'a BTreeMap<RepoPath, String>,
}

fn cargo_manifests(facts: &RepoFacts) -> BTreeSet<String> {
    facts
        .rust_roots
        .iter()
        .flat_map(|root| {
            std::iter::once(root.manifest.to_string()).chain(
                root.members
                    .iter()
                    .map(|member| member.manifest.to_string()),
            )
        })
        .collect()
}

fn bin_targets(facts: &RepoFacts) -> BTreeSet<(String, String, String)> {
    let mut found = BTreeSet::new();
    for root in &facts.rust_roots {
        for member in &root.members {
            for target in &member.targets {
                if target.kinds.contains(&TargetKind::Bin) && !target.requires_features {
                    for manifest in [&root.manifest, &member.manifest] {
                        found.insert((
                            manifest.to_string(),
                            member.name.to_string(),
                            target.name.to_string(),
                        ));
                    }
                }
            }
        }
    }
    found
}

fn tracked_workflows(view: &RepoView) -> impl Iterator<Item = (String, String)> + '_ {
    view.files
        .iter()
        .filter(|(path, _)| {
            let name = path.as_str();
            name.strip_prefix(".github/workflows/")
                .is_some_and(|relative| !relative.contains('/'))
                && std::path::Path::new(name)
                    .extension()
                    .is_some_and(|ext| ext == "yml" || ext == "yaml")
        })
        .filter(|(_, bytes)| owner_of(bytes) != Owner::VelnorGen)
        .map(|(path, bytes)| {
            (
                path.to_string(),
                String::from_utf8_lossy(bytes).into_owned(),
            )
        })
}

fn all_workflows(view: &RepoView, generated: &BTreeMap<RepoPath, String>) -> Vec<WorkflowFacts> {
    tracked_workflows(view)
        .chain(
            generated
                .iter()
                .map(|(path, text)| (path.to_string(), text.clone())),
        )
        .map(|(path, text)| workflow_facts(&path, &text))
        .collect()
}

fn workflow_names(workflows: &[WorkflowFacts]) -> BTreeSet<String> {
    workflows.iter().map(|flow| flow.name.clone()).collect()
}

fn push_workflows(workflows: &[WorkflowFacts]) -> BTreeSet<String> {
    workflows
        .iter()
        .filter(|flow| flow.pushes)
        .map(|flow| flow.name.clone())
        .collect()
}

fn release_files(
    view: &RepoView,
    reality: Option<&Reality<'_>>,
    runners: ReleaseRunners,
) -> Result<ReleaseFiles, GenerateError> {
    let text = |path: &RepoPath| -> Result<Option<String>, GenerateError> {
        view.files
            .get(path)
            .map(|bytes| {
                String::from_utf8(bytes.clone())
                    .map_err(|_| GenerateError::ReleaseFileNotUtf8(path.clone()))
            })
            .transpose()
    };
    let mut release_plz_toml = BTreeMap::new();
    for path in view.files.keys() {
        if path.as_str().rsplit('/').next() == Some(RELEASE_PLZ_FILE) {
            let root = path
                .parent()
                .map_or_else(|| ".".to_owned(), |p| p.to_string());
            release_plz_toml.insert(root, text(path)?.unwrap_or_default());
        }
    }
    let mut mise_tomls = Vec::new();
    for config in &MISE_CONFIGS {
        mise_tomls.extend(text(config)?);
    }
    let mut cargo_configs = BTreeMap::new();
    for path in view.files.keys() {
        let name = path.as_str();
        if name == ".cargo/config.toml"
            || name == ".cargo/config"
            || name.ends_with("/.cargo/config.toml")
            || name.ends_with("/.cargo/config")
        {
            cargo_configs.insert(name.to_owned(), text(path)?.unwrap_or_default());
        }
    }
    let mut cargo_manifest_texts = BTreeMap::new();
    for path in view.files.keys() {
        let name = path.as_str();
        if name == "Cargo.toml" || name.ends_with("/Cargo.toml") {
            cargo_manifest_texts.insert(name.to_owned(), text(path)?.unwrap_or_default());
        }
    }
    let mut toolchain_files = BTreeMap::new();
    for path in view.files.keys() {
        if matches!(
            path.as_str().rsplit('/').next(),
            Some("rust-toolchain" | "rust-toolchain.toml")
        ) {
            toolchain_files.insert(path.to_string(), text(path)?.unwrap_or_default());
        }
    }
    let workflows = reality.map(|known| all_workflows(view, known.generated));
    Ok(ReleaseFiles {
        runners,
        release_toml: text(&RELEASE_CONFIG_PATH)?,
        release_plz_toml,
        mise_tomls,
        cargo_configs,
        toolchain_files,
        symlinks: view.symlinks.iter().map(ToString::to_string).collect(),
        gitlinks: view.gitlinks.iter().map(ToString::to_string).collect(),
        git_tracked_paths: Some(view.tracked_paths.iter().map(ToString::to_string).collect()),
        rust_metadata: (!view.rust_metadata.is_empty()).then(|| view.rust_metadata.clone()),
        bin_targets: reality.map(|known| bin_targets(known.facts)),
        tracked_paths: reality.map(|_| {
            view.tracked_paths
                .iter()
                .chain(view.files.keys())
                .map(ToString::to_string)
                .collect()
        }),
        cargo_manifest_texts,
        cargo_manifests: reality.map(|known| cargo_manifests(known.facts)),
        workflow_names: workflows.as_deref().map(workflow_names),
        push_workflows: workflows.as_deref().map(push_workflows),
        mise_lock: text(&MISE_LOCK)?.unwrap_or_default(),
        mbx_opt_out: reality.is_some_and(|known| !known.facts.config.mbx.routed()),
    })
}
