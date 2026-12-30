// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::helper_gates::{
    APART_LANE_HELPER, APART_WASTE_HELPER, BUDGET_MODES_HELPER, CHECK_ALONE_POST_MERGE_HELPER,
    DOCS_POST_MERGE_HELPER, FILE_TASK_HELPER, GATE_SHARES_CONTROL_HELPER, HELPER_MINIMUM,
    INPUTS_IDENTITY_HELPER, MERGE_GROUP_HELPER, NEXTEST_WEAKENINGS_HELPER, PRIVATE_HANDOFF_HELPER,
    PRIVATE_SOURCES_HELPER, REQUIRED_CHECK_HELPER, SCOPED_LOCKS_HELPER,
};
use velnor_model::{
    DocsRun, HOMEBREW_CONFIG_PATH, HelperRelease, HelperVersion, LintKind, MisePlatform, Platform,
    PushAfterMergeGroup, RELEASE_CONFIG_PATH, RUNNER_X64, RepoFacts, RepoView, RunnerLabel,
    TestLane, WORKFLOWS_CONFIG_PATH,
};

use velnor_rust::{check_lint_tools, check_mbx, check_tools, complete_profile};

use crate::{COMPATIBLE_HELPER_SERIES, GenerateError, PrivateSourcesRefusal};

pub(crate) fn check_helper(facts: &RepoFacts) -> Result<&HelperRelease, GenerateError> {
    let release = facts
        .helper
        .as_ref()
        .ok_or(GenerateError::HelperNotPinned)?;
    require_compatible(release.version())?;
    if !release.version().at_least(HELPER_MINIMUM) {
        return Err(GenerateError::HelperTooOld(release.version().clone()));
    }
    if nextest_weakening_needs_helper(facts)
        && !release.version().at_least(NEXTEST_WEAKENINGS_HELPER)
    {
        return Err(GenerateError::NextestWeakeningHelperTooOld(
            release.version().clone(),
        ));
    }
    if facts.config.lint.iter().any(names_a_file_task)
        && !release.version().at_least(FILE_TASK_HELPER)
    {
        return Err(GenerateError::FileTaskHelperTooOld(
            release.version().clone(),
        ));
    }
    if let Some(label) = macos_label(facts)
        && !release.digests().contains_key(&Platform::MacosArm64)
    {
        return Err(GenerateError::HelperLockLacksMacos {
            version: release.version().clone(),
            runner: label.to_string(),
        });
    }
    if facts.config.docs_run == DocsRun::PostMerge
        && !release.version().at_least(DOCS_POST_MERGE_HELPER)
    {
        return Err(GenerateError::DocsHelperTooOld(release.version().clone()));
    }
    if facts.config.check_alone_run == DocsRun::PostMerge
        && !release.version().at_least(CHECK_ALONE_POST_MERGE_HELPER)
    {
        return Err(GenerateError::CheckAloneHelperTooOld(
            release.version().clone(),
        ));
    }
    if facts.inputs_lock_identified && !release.version().at_least(INPUTS_IDENTITY_HELPER) {
        return Err(GenerateError::InputsLockHelperTooOld(
            release.version().clone(),
        ));
    }
    if facts.config.push_after_merge_group == PushAfterMergeGroup::SkipWhenQueueRunPassed
        && !release.version().at_least(MERGE_GROUP_HELPER)
    {
        return Err(GenerateError::MergeGroupHelperTooOld(
            release.version().clone(),
        ));
    }
    if facts.config.required_check != "Required"
        && !release.version().at_least(REQUIRED_CHECK_HELPER)
    {
        return Err(GenerateError::RequiredCheckHelperTooOld(
            release.version().clone(),
        ));
    }
    if facts.config.budget.is_some_and(|budget| budget.has_modes())
        && !release.version().at_least(BUDGET_MODES_HELPER)
    {
        return Err(GenerateError::BudgetModesHelperTooOld(
            release.version().clone(),
        ));
    }
    if facts
        .config
        .test_lanes
        .iter()
        .any(|lane| lane.runs_apart() && lane.builds_only(&facts.config.workspace_features))
        && !release.version().at_least(APART_LANE_HELPER)
    {
        return Err(GenerateError::ApartLaneHelperTooOld(
            release.version().clone(),
        ));
    }
    if facts.config.test_lanes.iter().any(TestLane::runs_apart)
        && !release.version().at_least(APART_WASTE_HELPER)
    {
        return Err(GenerateError::ApartWasteHelperTooOld(
            release.version().clone(),
        ));
    }
    if facts.config.private_sources.is_some() && !release.version().at_least(PRIVATE_SOURCES_HELPER)
    {
        return Err(GenerateError::PrivateSourcesHelperTooOld(
            release.version().clone(),
        ));
    }
    check_shared_gate(facts, release)?;
    check_private_handoff(facts, release)?;
    require_generator_digests(facts, release)?;
    Ok(release)
}

fn check_shared_gate(facts: &RepoFacts, release: &HelperRelease) -> Result<(), GenerateError> {
    if facts.config.gate_shares_control_runner()
        && !release.version().at_least(GATE_SHARES_CONTROL_HELPER)
    {
        return Err(GenerateError::GateSharesControlHelperTooOld(
            release.version().clone(),
        ));
    }
    Ok(())
}

fn names_a_file_task(lint: &velnor_model::LintJob) -> bool {
    matches!(&lint.kind, LintKind::MiseTask { task, .. } if task.starts_with("./"))
}

fn nextest_weakening_needs_helper(facts: &RepoFacts) -> bool {
    facts.weakenings.iter().any(|weakening| {
        let file = weakening.file.as_str();
        if file != ".config/nextest.toml" && !file.ends_with("/.config/nextest.toml") {
            return false;
        }
        if weakening.inherited_checked_profile_policy {
            return true;
        }
        let setting = weakening.setting.as_str();
        let checked_profile = ["default", "ci"]
            .iter()
            .any(|profile| checked_profile_setting(setting, profile));
        !checked_profile || setting.contains(".overrides default-filter =")
    })
}

fn checked_profile_setting(setting: &str, profile: &str) -> bool {
    let direct_scalar = ["retries", "slow-timeout", "run-extra-args"]
        .iter()
        .any(|key| setting.starts_with(&format!("profile.{profile} {key} =")));
    let direct_key = ["default-filter =", "overrides ", "scripts "]
        .iter()
        .any(|key| setting.starts_with(&format!("profile.{profile}.{key}")));
    direct_scalar || direct_key
}

fn check_private_handoff(facts: &RepoFacts, release: &HelperRelease) -> Result<(), GenerateError> {
    let Some(sources) = facts.config.private_sources.as_ref() else {
        return Ok(());
    };
    if sources.handoff().is_some() && !release.version().at_least(PRIVATE_HANDOFF_HELPER) {
        return Err(GenerateError::PrivateHandoffHelperTooOld(
            release.version().clone(),
        ));
    }
    if sources.requires_hosted_default_runner()
        && facts.config.hosted_runners.declares_self_hosted(RUNNER_X64)
    {
        return Err(GenerateError::PrivateSources(
            PrivateSourcesRefusal::ProducerNotHosted {
                label: RUNNER_X64.to_owned(),
                source: "rust-ci.toml",
            },
        ));
    }
    if sources.handoff().is_some() && facts.config.crates_mirror.is_some() {
        return Err(GenerateError::PrivateSources(
            PrivateSourcesRefusal::CratesMirror,
        ));
    }
    match sources.handoff() {
        None if release.version().at_least(PRIVATE_HANDOFF_HELPER) => {
            Err(GenerateError::PrivateSources(
                PrivateSourcesRefusal::HandoffKeys(release.version().clone()),
            ))
        }
        Some(_) if !facts.config.trusted_runners.is_empty() => Err(GenerateError::PrivateSources(
            PrivateSourcesRefusal::TrustedRunner,
        )),
        _ => Ok(()),
    }
}

fn require_generator_digests(
    facts: &RepoFacts,
    release: &HelperRelease,
) -> Result<(), GenerateError> {
    let wanted = facts
        .config
        .lint
        .iter()
        .any(|lint| matches!(lint.kind, LintKind::GeneratedCheck { .. }));
    if !wanted {
        return Ok(());
    }
    if is_macos_x64(facts) {
        return Err(GenerateError::GeneratorMacosX64 {
            runner: facts.config.runner.to_string(),
        });
    }
    let Some(digests) = release.generator_digests() else {
        return Err(GenerateError::GeneratorNotLocked(release.version().clone()));
    };
    let installs_archive = facts.config.lint.iter().any(|lint| {
        matches!(
            lint.kind,
            LintKind::GeneratedCheck {
                from_source: false,
                ..
            }
        )
    });
    if installs_archive && is_macos(facts) && !digests.contains_key(&Platform::MacosArm64) {
        return Err(GenerateError::GeneratorLockLacksMacos {
            version: release.version().clone(),
            runner: facts.config.runner.to_string(),
        });
    }
    Ok(())
}

fn macos_label(facts: &RepoFacts) -> Option<&RunnerLabel> {
    facts.config.runner_labels().find(|label| {
        MisePlatform::runner(label.as_str()).is_some_and(|platform| platform.matches("macos"))
    })
}

fn is_macos(facts: &RepoFacts) -> bool {
    MisePlatform::runner(facts.config.runner.as_str())
        .is_some_and(|platform| platform.matches("macos"))
}

fn is_macos_x64(facts: &RepoFacts) -> bool {
    MisePlatform::runner(facts.config.runner.as_str())
        .is_some_and(|platform| platform.matches("macos/x64"))
}

pub fn require_compatible(version: &HelperVersion) -> Result<(), GenerateError> {
    if version.series() == Some(COMPATIBLE_HELPER_SERIES) {
        Ok(())
    } else {
        Err(GenerateError::IncompatibleHelper(version.clone()))
    }
}

pub(crate) fn pinned_helper<'a>(
    view: &RepoView,
    facts: &'a RepoFacts,
) -> Result<Option<&'a HelperRelease>, GenerateError> {
    if !facts.rust_roots.is_empty() || facts.helper.is_some() || needs_pinned_helper(view, facts) {
        let helper = check_helper(facts)?;
        crate::key_gates::check_config_keys(view, helper.version())?;
        check_complete_profile(facts, helper)?;
        return Ok(Some(helper));
    }
    if crate::key_gates::required_helper(view).is_some() {
        return Err(GenerateError::HelperNotPinned);
    }
    Ok(None)
}

fn check_complete_profile(facts: &RepoFacts, helper: &HelperRelease) -> Result<(), GenerateError> {
    if complete_profile(facts) && !helper.version().at_least(SCOPED_LOCKS_HELPER) {
        return Err(GenerateError::ConfigKeyHelperTooOld {
            file: "rust-toolchain.toml".to_owned(),
            key: "toolchain.profile",
            value: Some("complete"),
            first: SCOPED_LOCKS_HELPER.first(),
            pinned: helper.version().clone(),
        });
    }
    Ok(())
}

pub(crate) fn check_stack_tools(view: &RepoView, facts: &RepoFacts) -> Result<(), GenerateError> {
    if !facts.rust_roots.is_empty() {
        check_tools(facts)?;
        check_mbx(facts, &view.files)?;
    } else if needs_lint_tools(facts) {
        check_lint_tools(facts)?;
    }
    Ok(())
}

fn needs_pinned_helper(view: &RepoView, facts: &RepoFacts) -> bool {
    view.files.contains_key(&WORKFLOWS_CONFIG_PATH)
        || view.files.contains_key(&RELEASE_CONFIG_PATH)
        || view.files.contains_key(&HOMEBREW_CONFIG_PATH)
        || facts.config.lint.iter().any(|lint| {
            matches!(
                lint.kind,
                LintKind::GeneratedCheck { .. } | LintKind::SecretPatterns { .. }
            ) || lint.planned()
        })
}

fn needs_lint_tools(facts: &RepoFacts) -> bool {
    facts.config.lint.iter().any(|lint| {
        matches!(
            lint.kind,
            LintKind::Arbitre { .. }
                | LintKind::Jactionlint { .. }
                | LintKind::Alint { .. }
                | LintKind::MiseTask { .. }
        )
    })
}
