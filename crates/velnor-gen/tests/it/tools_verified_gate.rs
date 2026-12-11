// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{RepoPath, RepoView, StepKind, When};
use velnor_rust::{detect, plan};

use crate::events::DENY_MISE;
use crate::facts::{TestResult, lock_pinned_tools};
use crate::pipeline::{pin_helper, view, workflow};

const BELOW: [&str; 3] = ["0.1.81", "0.1.109", "0.1.124"];
const AT_OR_ABOVE: [&str; 2] = ["0.1.125", "0.1.126"];
const GROUPS: &[u8] = b"shape = \"groups\"\n";
const SELF_HOSTED: &[u8] = b"runner = 'ubuntu-26.04-scale-set'\n";
const VERIFIED: &str = "steps.toolsverify.outcome != 'failure'";

fn with_policy(mut repo: RepoView) -> Result<RepoView, Box<dyn std::error::Error>> {
    for (path, text) in [("deny.toml", ""), ("mise.toml", DENY_MISE)] {
        let path = RepoPath::new(path)?;
        repo.tracked_paths.insert(path.clone());
        repo.files.insert(path, text.as_bytes().to_vec());
    }
    Ok(repo)
}

fn fixtures() -> Result<Vec<(&'static str, RepoView)>, Box<dyn std::error::Error>> {
    Ok(vec![
        ("default", view(&["Cargo.toml", "lab/Cargo.toml"], None)?),
        ("policy", with_policy(view(&["Cargo.toml"], None)?)?),
        ("groups", view(&["Cargo.toml", "lab/Cargo.toml"], Some(GROUPS))?),
        ("self-hosted", view(&["Cargo.toml"], Some(SELF_HOSTED))?),
    ])
}

fn cancel_tolerant(when: When) -> bool {
    match when {
        When::NotCancelled
        | When::NotCancelledPostMerge
        | When::NotCancelledVerifiedTools
        | When::NotCancelledPostMergeVerifiedTools
        | When::FetchSourcesVerifiedTools
        | When::Finalizer
        | When::Folded
        | When::FoldedVerifiedTools
        | When::FinalizerAfterProducer
        | When::ForkPullRequestAfterProducer
        | When::Always
        | When::PublishesCheck
        | When::PublishesCheckBeforeMerge
        | When::Failure
        | When::CacheDebug
        | When::DefaultBranchPushAfterNeeds
        | When::ScheduledOrDefaultBranchPushAfterNeeds
        | When::SaveBase
        | When::SaveBaseDecided
        | When::SaveSources
        | When::FetchSources
        | When::SaveDelta
        | When::SaveDeltaDecided => true,
        When::Success
        | When::PreparesCacheVerdict
        | When::Scheduled
        | When::ScheduledOrPush
        | When::DefaultBranchPush
        | When::SaveToolsOnDefaultBranch
        | When::RestoreToolsUnlessLocal
        | When::SaveToolsUnlessLocal
        | When::LookupToolsOnNodeHit
        | When::PrimeToolsFromNetwork
        | When::SaveVerifiedTools(_)
        | When::FullAudit
        | When::FullAuditOrPush
        | When::FullAuditOrPullRequest
        | When::FullAuditOrPushOrPullRequest
        | When::PullRequest
        | When::BaseExpired
        | When::SavingRun
        | When::ClearRunLabel
        | When::ClosedPullRequest => false,
    }
}

fn verified(when: When) -> bool {
    matches!(
        when,
        When::NotCancelledVerifiedTools
            | When::NotCancelledPostMergeVerifiedTools
            | When::FetchSourcesVerifiedTools
            | When::FoldedVerifiedTools
    )
}

fn runs_toolchain(kind: &StepKind) -> bool {
    matches!(
        kind,
        StepKind::Cargo(_)
            | StepKind::Lint(_)
            | StepKind::TestSetup { .. }
            | StepKind::Prepare(_)
            | StepKind::RustComponents(_)
            | StepKind::RustTargets(_)
            | StepKind::ToolsComponents
            | StepKind::SourcesFetch { .. }
            | StepKind::SourcesFetchAll { .. }
            | StepKind::PrivateFetch { .. }
            | StepKind::AdvisoryFetch { .. }
            | StepKind::TestGroupsCheck(_)
            | StepKind::InstallTools { .. }
            | StepKind::InstallMise
    )
}

fn checks_tools(kind: &StepKind) -> bool {
    matches!(kind, StepKind::ToolsLocal(verb, _) if verb.checks_tools())
}

#[test]
fn from_0_1_125_no_cancel_tolerant_step_follows_the_verify_step_unguarded() -> TestResult {
    let mut jobs_checked = 0;
    let mut unguarded = Vec::new();
    for (name, base) in fixtures()? {
        for pin in AT_OR_ABOVE {
            let mut repo = base.clone();
            pin_helper(&mut repo, pin)?;
            lock_pinned_tools(&mut repo)?;
            let planned = plan(&detect(&repo)?);
            for job in &planned.jobs {
                let Some(verify) = job.steps.iter().position(|step| checks_tools(&step.kind))
                else {
                    continue;
                };
                jobs_checked += 1;
                for step in &job.steps[verify + 1..] {
                    if cancel_tolerant(step.when)
                        && !verified(step.when)
                        && runs_toolchain(&step.kind)
                    {
                        unguarded.push(format!(
                            "{name} {pin} {}: {:?} {:?}",
                            job.id, step.when, step.kind
                        ));
                    }
                }
            }
        }
    }
    assert!(jobs_checked > 0);
    assert!(unguarded.is_empty(), "{unguarded:#?}");
    Ok(())
}

fn policy_conditions(pin: &str) -> Result<(String, Vec<String>), Box<dyn std::error::Error>> {
    let mut repo = with_policy(view(&["Cargo.toml"], None)?)?;
    pin_helper(&mut repo, pin)?;
    let text = workflow(&repo)?;
    let yaml = crate::yaml_tree::document(&text)?;
    assert!(yaml["jobs"]["policy"].is_null());
    let steps = yaml["jobs"]["rust"]["steps"]
        .as_array()
        .cloned()
        .ok_or("no rust job")?;
    let after_verify = steps
        .iter()
        .skip_while(|step| step["id"] != "toolsverify")
        .skip(1)
        .filter(|step| step["name"] == "Dependency policy")
        .map(|step| step["if"].as_str().unwrap_or_default().to_owned())
        .collect();
    Ok((text, after_verify))
}

#[test]
fn from_0_1_125_the_policy_cargo_steps_wait_for_the_verify_step() -> TestResult {
    for pin in AT_OR_ABOVE {
        let (_, conditions) = policy_conditions(pin)?;
        assert!(!conditions.is_empty(), "{pin}");
        for condition in conditions {
            assert!(condition.contains("!cancelled()"), "{pin}: {condition}");
            assert!(condition.contains(VERIFIED), "{pin}: {condition}");
        }
    }
    Ok(())
}

#[test]
fn below_0_1_125_no_condition_mentions_the_verify_outcome() -> TestResult {
    for pin in BELOW {
        let (text, conditions) = policy_conditions(pin)?;
        assert!(!text.contains("toolsverify.outcome"), "{pin}");
        for condition in conditions {
            assert!(condition.contains("!cancelled()"), "{pin}: {condition}");
        }
    }
    Ok(())
}
