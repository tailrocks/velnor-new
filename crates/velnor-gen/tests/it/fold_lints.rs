// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use serde_json::Value;
use velnor_model::RepoPath;

use crate::facts::{TestResult, lock_pinned_tools};
use crate::lint_gate::{needs_of, spec, verdict};
use crate::lint_lane::{LINT, MISE, repo};
use crate::pipeline::{pin_helper, workflow};
use crate::yaml_tree::document;

const POLICY_TOOLS: &str = "jactionlint = \"2.4.0\"\n\"aqua:EmbarkStudios/cargo-deny\" = \"0.18.3\"\ncargo-machete = \"0.9.1\"\n";
const FOLDED_RUNS: [&str; 5] = [
    "jactionlint ",
    "alint --format github",
    "bash scripts/alint-line-cap-probe.sh",
    "mise run --force --skip-tools lint-generator-samples",
    ". \"$VELNOR_EXEC\" run -- cargo",
];

pub(crate) fn with_policy(
    config: &str,
) -> Result<velnor_model::RepoView, Box<dyn std::error::Error>> {
    let mut repo = repo(config)?;
    let mise = MISE.replace("jactionlint = \"2.4.0\"\n", POLICY_TOOLS);
    repo.files
        .insert(RepoPath::new("mise.toml")?, mise.into_bytes());
    repo.files.insert(RepoPath::new("deny.toml")?, Vec::new());
    repo.tracked_paths.insert(RepoPath::new("deny.toml")?);
    Ok(repo)
}

pub(crate) fn jobs_of(text: &str) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(document(text)?["jobs"].clone())
}

pub(crate) fn steps(job: &Value) -> Vec<Value> {
    job["steps"].as_array().cloned().unwrap_or_default()
}

pub(crate) fn is_folded(step: &Value) -> bool {
    step["name"] == "Dependency policy"
        || step["name"] == "Unused dependencies"
        || step["run"]
            .as_str()
            .is_some_and(|run| FOLDED_RUNS[..4].iter().any(|tool| run.starts_with(tool)))
        || (step["name"] == "Install tools" && step["with"]["install_args"].is_string())
}

fn names(map: &Value) -> BTreeSet<String> {
    map.as_object()
        .into_iter()
        .flat_map(|jobs| jobs.keys().cloned())
        .collect()
}

#[test]
fn a_one_job_workflow_runs_its_policy_and_short_lints_as_steps_of_the_rust_job() -> TestResult {
    let text = workflow(&with_policy(LINT)?)?;
    let jobs = jobs_of(&text)?;
    let expected: BTreeSet<String> = ["rust", "required", "cache", "rust-trim", "lint-alint"]
        .map(str::to_owned)
        .into();
    assert_eq!(names(&jobs), expected, "{text}");
    assert_eq!(needs_of(&text)?, ["rust", "lint-alint"]);
    let gated: Vec<String> = spec(&text)?
        .jobs
        .iter()
        .map(|job| job.id.to_string())
        .collect();
    assert_eq!(gated, ["lint-alint", "rust"]);
    let rust = steps(&jobs["rust"]);
    assert!(rust.iter().all(|step| {
        !step["run"].as_str().is_some_and(|run| {
            run.starts_with("bash scripts/alint-line-cap-probe.sh")
                || run.starts_with("alint --format")
        }) && !step["with"]["install_args"]
                .as_str()
                .is_some_and(|tools| tools.contains("alint"))
    }));
    let last_cargo = rust
        .iter()
        .rposition(|step| {
            step["run"].as_str().is_some_and(|run| {
                run.contains(" run -- cargo")
                    && !run.contains("cargo-deny")
                    && !run.contains("cargo machete")
            })
        })
        .ok_or("no cargo step")?;
    let folded: Vec<(usize, &Value)> = rust
        .iter()
        .enumerate()
        .filter(|(_, step)| is_folded(step))
        .collect();
    assert_eq!(folded.len(), 6, "{folded:?}");
    assert!(folded.iter().all(|(at, _)| *at > last_cargo), "{folded:?}");
    for (_, step) in &folded {
        assert!(step["continue-on-error"].is_null(), "{step}");
    }
    let timeouts: Vec<(String, u64)> = folded
        .iter()
        .filter_map(|(_, step)| {
            Some((
                step["run"].as_str()?.to_owned(),
                step["timeout-minutes"].as_u64()?,
            ))
        })
        .collect();
    assert_eq!(timeouts.len(), 2, "{timeouts:?}");
    assert!(
        timeouts
            .iter()
            .all(|(run, minutes)| { *minutes == if run.starts_with("mise run") { 5 } else { 10 } })
    );
    for (_, step) in folded.iter().filter(|(_, step)| {
        step["name"] != "Dependency policy" && step["name"] != "Unused dependencies"
    }) {
        assert_eq!(step["if"], "${{ !cancelled() }}", "{step}");
    }
    Ok(())
}

#[test]
fn a_failing_folded_step_fails_the_gate_through_the_rust_job_alone() -> TestResult {
    let text = workflow(&with_policy(LINT)?)?;
    let (green, table) = verdict(&text, |_| Some("success"))?;
    assert!(green, "{table}");
    for result in ["failure", "cancelled", "skipped"] {
        let (green, table) = verdict(&text, |_| Some(result))?;
        assert!(!green, "{result}: {table}");
    }
    Ok(())
}

#[test]
fn the_rust_job_keeps_the_read_only_authority_for_the_folded_steps() -> TestResult {
    let text = workflow(&with_policy(LINT)?)?;
    let document = document(&text)?;
    assert_eq!(
        document["permissions"],
        serde_json::json!({"contents": "read"})
    );
    let rust = &document["jobs"]["rust"];
    let granted = rust["permissions"].as_object().ok_or("no permissions")?;
    assert!(
        granted.values().all(|access| access == "read"),
        "{granted:?}"
    );
    assert_eq!(granted.get("contents"), Some(&Value::from("read")));
    for step in steps(rust).iter().filter(|step| is_folded(step)) {
        assert!(
            step["permissions"].is_null() && step["env"]["GITHUB_TOKEN"].is_null(),
            "{step}"
        );
    }
    Ok(())
}

#[test]
fn a_lint_over_ten_minutes_stays_a_job_while_its_short_sibling_folds() -> TestResult {
    let config = "[[lint]]\nkind = 'jactionlint'\n\n[[lint]]\nkind = 'mise-task'\ntask = 'check'\ntimeout_minutes = 11\n";
    let text = workflow(&repo(config)?)?;
    let jobs = jobs_of(&text)?;
    assert!(jobs["lint-jactionlint"].is_null(), "{text}");
    assert!(
        steps(&jobs["rust"]).iter().any(|step| step["run"]
            .as_str()
            .is_some_and(|run| run.starts_with("jactionlint"))),
        "{text}"
    );
    assert_eq!(jobs["lint-check"]["timeout-minutes"], 11);
    assert!(needs_of(&text)?.contains(&"lint-check".to_owned()));
    assert!(
        spec(&text)?
            .jobs
            .iter()
            .any(|job| job.id.to_string() == "lint-check")
    );
    Ok(())
}

#[test]
fn a_lint_with_job_own_stays_a_job_while_its_sibling_folds() -> TestResult {
    let config = "[[lint]]\nkind = 'jactionlint'\n\n[[lint]]\njob = 'own'\nkind = 'mise-task'\ntask = 'check'\n";
    let text = workflow(&repo(config)?)?;
    let jobs = jobs_of(&text)?;
    assert!(jobs["lint-jactionlint"].is_null(), "{text}");
    assert!(jobs["lint-check"].is_object(), "{text}");
    assert_eq!(needs_of(&text)?, ["rust", "lint-check"]);
    assert!(
        spec(&text)?
            .jobs
            .iter()
            .any(|job| job.id.to_string() == "lint-check")
    );
    Ok(())
}

#[test]
fn folded_lints_wait_for_the_tools_verification_from_helper_0_1_125() -> TestResult {
    for (pin, verified) in [("0.1.124", false), ("0.1.126", true)] {
        let mut repo = repo("[[lint]]\nkind = 'jactionlint'\n")?;
        pin_helper(&mut repo, pin)?;
        lock_pinned_tools(&mut repo)?;
        let text = workflow(&repo)?;
        let rust = steps(&jobs_of(&text)?["rust"]);
        let verify = rust.iter().position(|step| step["id"] == "toolsverify");
        assert!(verify.is_some() || !verified, "{pin}");
        let folded: Vec<&Value> = rust.iter().filter(|step| is_folded(step)).collect();
        assert_eq!(folded.len(), 2, "{pin}: {folded:?}");
        for step in folded {
            let condition = step["if"].as_str().unwrap_or_default();
            assert!(condition.contains("!cancelled()"), "{pin}: {condition}");
            assert_eq!(
                condition.contains("steps.toolsverify.outcome != 'failure'"),
                verified,
                "{pin}: {condition}"
            );
        }
    }
    Ok(())
}

#[test]
fn the_job_key_is_validated_and_needs_the_helper_that_reads_it() -> TestResult {
    let lane = workflow(&repo("[[lint]]\nkind = 'jactionlint'\njob = 'lane'\n")?).err();
    assert!(
        lane.is_some_and(|error| error.to_string().contains("lint.job")),
        "a value other than own must be refused naming lint.job"
    );
    let mut old = repo("[[lint]]\nkind = 'jactionlint'\njob = 'own'\n")?;
    pin_helper(&mut old, "0.1.129")?;
    let error = workflow(&old)
        .err()
        .ok_or("accepted at 0.1.129")?
        .to_string();
    assert!(
        error.contains("lint.job") && error.contains("130"),
        "{error}"
    );
    Ok(())
}

#[test]
fn policy_steps_exist_only_for_a_deny_config_or_a_pinned_machete() -> TestResult {
    let names_in = |files: &[(&str, &str)]| -> Result<Vec<String>, Box<dyn std::error::Error>> {
        let mut repo = repo("")?;
        for (path, text) in files {
            let path = RepoPath::new(*path)?;
            repo.tracked_paths.insert(path.clone());
            repo.files.insert(path, text.as_bytes().to_vec());
        }
        let text = workflow(&repo)?;
        assert!(!text.contains("\n  policy:\n"), "{text}");
        Ok(steps(&jobs_of(&text)?["rust"])
            .iter()
            .filter_map(|step| step["name"].as_str().map(str::to_owned))
            .filter(|name| name == "Dependency policy" || name == "Unused dependencies")
            .collect())
    };
    let deny_mise = MISE.replace(
        "jactionlint = \"2.4.0\"\n",
        "jactionlint = \"2.4.0\"\n\"aqua:EmbarkStudios/cargo-deny\" = \"0.18.3\"\n",
    );
    let machete_mise = MISE.replace(
        "jactionlint = \"2.4.0\"\n",
        "jactionlint = \"2.4.0\"\ncargo-machete = \"0.9.1\"\n",
    );
    assert_eq!(names_in(&[])?, Vec::<String>::new());
    assert_eq!(
        names_in(&[("deny.toml", ""), ("mise.toml", &deny_mise)])?,
        ["Dependency policy"]
    );
    assert_eq!(
        names_in(&[("mise.toml", &machete_mise)])?,
        ["Unused dependencies"]
    );
    Ok(())
}

#[test]
fn the_folded_policy_runs_after_the_tools_are_restored_recorded_and_saved() -> TestResult {
    use crate::tools_cache::saver::{named, rendered, runs, steps_of};
    let text = rendered(crate::events::DENY_MISE)?;
    assert!(!text.contains("\n  policy:\n"), "{text}");
    let steps = steps_of(&text, "rust")?;
    let at = |matches: &dyn Fn(&Value) -> bool| steps.iter().position(matches);
    let restore = at(&|step| step["id"] == "toolslocal" || step["id"] == "tools")
        .ok_or("no tools restore")?;
    let record = at(&named("Record anchor")).ok_or("no Record anchor")?;
    let save = at(&|step| runs(step, "tools-local save")).ok_or("no tools-local save")?;
    let deny = at(&named("Dependency policy")).ok_or("no deny step")?;
    assert!(
        restore < record && record < save && save < deny,
        "{steps:?}"
    );
    Ok(())
}
