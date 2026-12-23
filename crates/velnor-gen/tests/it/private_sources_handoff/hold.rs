// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use serde_json::Value;
use velnor_gen::expected_files;
use velnor_model::{PREVIEW_WORKFLOW_PATH, RELEASE_WORKFLOW_PATH, RepoView, WORKFLOW_PATH};
use velnor_render::IMAGE_WORKFLOW_PATH;
use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use super::{ASSET, HANDOFF_SECTION, PRODUCER, ci_view, image_assets_view, release_repo, steps};
use crate::facts::TestResult;
use crate::release_fixture::APP;
use crate::release_preview::{pin_helper, view_with};
use crate::yaml_tree::document;

pub(super) const BEFORE_HOLD: &str = "0.1.142";
pub(crate) const HOLD: &str = "0.1.143";
pub(super) const QUEUE: &str = "0.1.144";
const RECIPIENTS: &str = "VELNOR_SOURCES_RECIPIENTS";
const KEY_WAIT: u64 = 15;
const FETCH_AND_UPLOAD: u64 = 10;
const HOSTED_LIMIT: u64 = 360;
const FAMILY: &str = "family_tag = \"tools-v{{ version }}\"\nattest = true\n[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\", \"linux-arm64\"]\n";

type Trees = Vec<(&'static str, Value)>;

pub(crate) fn pinned(mut view: RepoView, helper: &str) -> Result<RepoView, Box<dyn Error>> {
    let lock = String::from_utf8(view.files.remove(&LOCK_PATH).ok_or("no lock")?)?;
    let older = lock
        .strip_prefix("version = \"")
        .and_then(|rest| rest.split('"').next())
        .ok_or("no pinned version")?;
    view.files
        .insert(LOCK_PATH, lock.replace(older, helper).into_bytes());
    Ok(view)
}

pub(super) fn producer_trees(helper: &str, ci_head: &str) -> Result<Trees, Box<dyn Error>> {
    let config = format!("{ci_head}{HANDOFF_SECTION}{ASSET}");
    [
        (
            "ci",
            ci_view(&["Cargo.toml", "tools/Cargo.toml"], &config)?,
            WORKFLOW_PATH,
        ),
        ("release", release_repo(&config)?, RELEASE_WORKFLOW_PATH),
        ("image", image_assets_view()?, IMAGE_WORKFLOW_PATH),
    ]
    .into_iter()
    .map(|(name, view, path)| {
        let mut files = expected_files(&pinned(view, helper)?)?;
        Ok((name, document(&files.remove(&path).ok_or(name)?)?))
    })
    .collect()
}

fn running<'a>(producer: &'a Value, needle: &str) -> Option<&'a Value> {
    steps(producer)
        .iter()
        .find(|step| step["run"].as_str().is_some_and(|run| run.contains(needle)))
}

fn argument(step: &Value, name: &str) -> Result<u64, Box<dyn Error>> {
    let mut words = step["run"].as_str().unwrap_or_default().split_whitespace();
    words
        .find(|word| *word == name)
        .and_then(|_| words.next())
        .ok_or_else(|| format!("no {name} in {step}"))?
        .parse()
        .map_err(Into::into)
}

fn longest_recipient(step: &Value) -> Result<u64, Box<dyn Error>> {
    step["env"][RECIPIENTS]
        .as_str()
        .ok_or("no recipients")?
        .split("\"timeout_minutes\":")
        .skip(1)
        .filter_map(|rest| rest.split(',').next()?.parse().ok())
        .max()
        .ok_or_else(|| "no recipient".into())
}

#[test]
fn the_hold_step_sees_neither_the_signing_key_nor_the_artifact_token() -> TestResult {
    for (name, tree) in producer_trees(HOLD, "")? {
        let producer = &tree["jobs"][PRODUCER];
        let hold = running(producer, "sources hold ").ok_or("no hold")?;
        let seal = running(producer, "sources seal ").ok_or("no seal")?;
        let mut names: Vec<&String> = hold["env"].as_object().ok_or("no env")?.keys().collect();
        names.sort();
        assert_eq!(
            names,
            [
                "ACTIONS_RUNTIME_TOKEN",
                "GITHUB_TOKEN",
                "VELNOR_API_URL",
                RECIPIENTS
            ],
            "{name}"
        );
        assert_eq!(hold["env"]["ACTIONS_RUNTIME_TOKEN"], "", "{name}");
        assert!(!hold.to_string().contains("secrets."), "{name}: {hold}");
        assert_eq!(hold["env"][RECIPIENTS], seal["env"][RECIPIENTS], "{name}");
        assert!(hold["if"].is_null(), "a failed seal needs no hold: {hold}");
    }
    Ok(())
}

#[test]
fn the_hold_ends_before_the_job_timeout_even_after_the_longest_seal() -> TestResult {
    for (helper, ci_head) in [
        (HOLD, "timeout_minutes = 5\n"),
        (HOLD, "timeout_minutes = 90\n"),
        (HOLD, "timeout_minutes = 160\n"),
        (QUEUE, "timeout_minutes = 5\n"),
        (QUEUE, "timeout_minutes = 90\n"),
    ] {
        for (name, tree) in producer_trees(helper, ci_head)? {
            let producer = &tree["jobs"][PRODUCER];
            let hold = running(producer, "sources hold ")
                .ok_or_else(|| format!("{name} {ci_head}: no hold in {producer}"))?;
            let budget = running(producer, "sources budget ").ok_or("no budget")?;
            let minutes = argument(hold, "--minutes")?;
            let timeout = producer["timeout-minutes"].as_u64().ok_or("no timeout")?;
            let longest = longest_recipient(running(producer, "sources seal ").ok_or("no seal")?)?;
            let case = format!("{helper} {name} {ci_head}: {minutes} of {timeout}, longest {longest}");
            assert_eq!(argument(budget, "--hold-minutes")?, longest, "{case}");
            assert!(
                minutes > 0 && longest + KEY_WAIT + FETCH_AND_UPLOAD + minutes < timeout,
                "{case}"
            );
            let until = argument(hold, "--until-job-minute")?;
            assert!(
                (longest + KEY_WAIT..timeout).contains(&until),
                "a short seal leaves time for the longest recipient: {until}, {case}"
            );
            assert!(timeout <= HOSTED_LIMIT, "{case}");
            assert!(
                timeout >= (longest * 2 + KEY_WAIT).min(HOSTED_LIMIT),
                "{case}"
            );
        }
    }
    Ok(())
}

#[test]
fn job_timeouts_too_long_for_the_longest_seal_still_get_a_hold_after_a_short_one() -> TestResult {
    let mut long = 0;
    for (name, tree) in producer_trees(HOLD, "timeout_minutes = 180\n")? {
        let producer = &tree["jobs"][PRODUCER];
        let hold = running(producer, "sources hold ").ok_or_else(|| format!("{name}: no hold"))?;
        let timeout = producer["timeout-minutes"].as_u64().ok_or("no timeout")?;
        let until = argument(hold, "--until-job-minute")?;
        assert_eq!(until, timeout.min(HOSTED_LIMIT) - 5, "{name}");
        long += usize::from(argument(hold, "--minutes")? == 0);
    }
    assert!(long > 0, "no producer has a timeout that leaves no time after the longest seal");
    Ok(())
}

#[test]
fn a_runner_without_time_for_a_hold_gets_none() -> TestResult {
    let config = HANDOFF_SECTION.replace(
        "[private_sources]\n",
        "[private_sources]\nrunner = 'ubuntu-slim'\n",
    );
    let view = pinned(ci_view(&["Cargo.toml"], &config)?, HOLD)?;
    let mut files = expected_files(&view)?;
    let tree = document(&files.remove(&WORKFLOW_PATH).ok_or("no ci.yml")?)?;
    let producer = &tree["jobs"][PRODUCER];
    assert_eq!(producer["runs-on"], "ubuntu-slim");
    assert!(running(producer, "sources seal ").is_some());
    assert!(running(producer, "sources hold ").is_none(), "{producer}");
    Ok(())
}

fn family(extra: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut view = view_with(&[APP], &format!("{FAMILY}{extra}"))?;
    pin_helper(&mut view, HOLD);
    view.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{HANDOFF_SECTION}").into_bytes(),
    );
    Ok(view)
}

#[test]
fn an_optional_build_gets_a_copy_but_its_failure_is_not_held_for() -> TestResult {
    let mut files = expected_files(&family("optional_platforms = [\"linux-arm64\"]\n")?)?;
    let tree = document(
        &files
            .remove(&RELEASE_WORKFLOW_PATH)
            .ok_or("no release.yml")?,
    )?;
    assert_eq!(
        tree["jobs"]["build-app-linux-arm64"]["continue-on-error"],
        true
    );
    let producer = &tree["jobs"][PRODUCER];
    let listed = |needle: &str| -> Result<(bool, bool), Box<dyn Error>> {
        let step = running(producer, needle).ok_or_else(|| format!("no {needle}"))?;
        let text = step["env"][RECIPIENTS].as_str().ok_or("no recipients")?;
        Ok((
            text.contains("\"build-app-linux-x64\""),
            text.contains("\"build-app-linux-arm64\""),
        ))
    };
    assert_eq!(listed("sources seal ")?, (true, true));
    assert_eq!(listed("sources hold ")?, (true, false));
    Ok(())
}

#[test]
fn a_preview_release_has_no_hold_because_its_attempts_cannot_be_partial() -> TestResult {
    let mut files = expected_files(&family("[preview]\n")?)?;
    let tree = document(
        &files
            .remove(&PREVIEW_WORKFLOW_PATH)
            .ok_or("no preview.yml")?,
    )?;
    let producer = &tree["jobs"][PRODUCER];
    assert!(running(producer, "sources seal ").is_some(), "{tree}");
    assert!(running(producer, "sources hold ").is_none(), "{producer}");
    Ok(())
}

#[test]
fn below_the_helper_that_has_hold_the_producer_is_unchanged() -> TestResult {
    for (name, tree) in producer_trees(BEFORE_HOLD, "")? {
        let producer = &tree["jobs"][PRODUCER];
        let seal = running(producer, "sources seal ").ok_or("no seal")?;
        assert!(!producer.to_string().contains("hold"), "{name}: {producer}");
        assert_eq!(
            producer["timeout-minutes"].as_u64(),
            Some(longest_recipient(seal)? + KEY_WAIT),
            "{name}"
        );
    }
    Ok(())
}
