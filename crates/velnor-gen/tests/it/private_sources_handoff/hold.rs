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

pub(super) const BEFORE_HOLD: &str = "0.1.143";
pub(crate) const HOLD: &str = "0.1.144";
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

fn queue_wait(step: &Value) -> Result<Option<u64>, Box<dyn Error>> {
    let mut words = step["run"].as_str().unwrap_or_default().split_whitespace();
    while let Some(word) = words.next() {
        if word == "--queue-wait-minutes" {
            let value = words
                .next()
                .ok_or_else(|| format!("no value for --queue-wait-minutes in {step}"))?;
            return value.parse().map(Some).map_err(Into::into);
        }
    }
    Ok(None)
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

fn family_with(extra: &str, section: &str) -> Result<RepoView, Box<dyn Error>> {
    let mut view = view_with(&[APP], &format!("{FAMILY}{extra}"))?;
    pin_helper(&mut view, HOLD);
    view.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{section}").into_bytes(),
    );
    Ok(view)
}

fn family(extra: &str) -> Result<RepoView, Box<dyn Error>> {
    family_with(extra, HANDOFF_SECTION)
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
        let budget = running(producer, "sources budget ").ok_or("no budget")?;
        let seal = running(producer, "sources seal ").ok_or("no seal")?;
        assert_eq!(queue_wait(budget)?, None, "{name}");
        assert_eq!(queue_wait(seal)?, None, "{name}");
        assert!(!producer.to_string().contains("hold"), "{name}: {producer}");
        assert_eq!(
            producer["timeout-minutes"].as_u64(),
            Some(longest_recipient(seal)? + KEY_WAIT),
            "{name}"
        );
    }
    Ok(())
}

#[test]
fn queue_wait_floor_is_rendered_only_for_hosted_or_opted_in_producers() -> TestResult {
    let self_hosted = with_line("runner = 'ubuntu-26.04-scale-set'\n");
    let self_hosted_hold = with_line("runner = 'ubuntu-26.04-scale-set'\nhold = true\n");
    let explicit_runner = with_line("runner = 'ubuntu-26.04'\n");
    let explicit_runner_hold = with_line("runner = 'ubuntu-26.04'\nhold = true\n");
    let disabled = with_line("hold = false\n");
    for (case, section, queue, has_hold, timeout) in [
        ("hosted", HANDOFF_SECTION, Some(120), true, 210),
        ("hosted disabled", disabled.as_str(), Some(120), false, 135),
        ("self-hosted", self_hosted.as_str(), None, false, 75),
        ("self-hosted hold", self_hosted_hold.as_str(), Some(120), true, 210),
        ("explicit runner", explicit_runner.as_str(), None, false, 75),
        ("explicit runner hold", explicit_runner_hold.as_str(), Some(120), true, 210),
    ] {
        for (name, tree) in guard_trees(section, QUEUE)? {
            let producer = &tree["jobs"][PRODUCER];
            let budget = running(producer, "sources budget ").ok_or("no budget")?;
            let seal = running(producer, "sources seal ").ok_or("no seal")?;
            let hold = running(producer, "sources hold ");
            assert_eq!(queue_wait(budget)?, queue, "{case} {name} budget");
            assert_eq!(queue_wait(seal)?, queue, "{case} {name} seal");
            assert_eq!(
                producer["timeout-minutes"].as_u64(),
                Some(timeout),
                "{case} {name}"
            );
            if has_hold {
                let hold = hold.ok_or_else(|| format!("{case} {name}: no hold"))?;
                assert_eq!(queue_wait(hold)?, queue, "{case} {name} hold");
                assert_eq!(argument(hold, "--minutes")?, 60, "{case} {name}");
                assert_eq!(
                    argument(hold, "--until-job-minute")?,
                    205,
                    "{case} {name}"
                );
                assert_eq!(
                    argument(budget, "--hold-minutes")?,
                    60,
                    "{case} {name}"
                );
            } else {
                assert!(hold.is_none(), "{case} {name}: {producer}");
            }
        }
    }
    Ok(())
}

fn with_line(line: &str) -> String {
    HANDOFF_SECTION.replace("[private_sources]\n", &format!("[private_sources]\n{line}"))
}

fn guard_trees(section: &str, helper: &str) -> Result<Trees, Box<dyn Error>> {
    let config = format!("{section}{ASSET}");
    [
        (
            "ci",
            ci_view(&["Cargo.toml", "tools/Cargo.toml"], &config)?,
            WORKFLOW_PATH,
        ),
        ("release", release_repo(&config)?, RELEASE_WORKFLOW_PATH),
    ]
    .into_iter()
    .map(|(name, view, path)| {
        let mut files = expected_files(&pinned(view, helper)?)?;
        Ok((name, document(&files.remove(&path).ok_or(name)?)?))
    })
    .collect()
}

fn has_hold(tree: &Value) -> bool {
    running(&tree["jobs"][PRODUCER], "sources hold ").is_some()
}

#[test]
fn a_self_hosted_producer_gets_a_hold_only_when_configured() -> TestResult {
    let self_hosted = with_line("runner = 'ubuntu-26.04-scale-set'\n");
    for (name, tree) in guard_trees(&self_hosted, HOLD)? {
        assert!(!has_hold(&tree), "{name}: {}", tree["jobs"][PRODUCER]);
    }
    let enabled = with_line("runner = 'ubuntu-26.04-scale-set'\nhold = true\n");
    for (name, tree) in guard_trees(&enabled, HOLD)? {
        assert!(has_hold(&tree), "{name}: {}", tree["jobs"][PRODUCER]);
    }
    let hosted_spelling = with_line("runner = 'ubuntu-26.04'\n");
    for (name, tree) in guard_trees(&hosted_spelling, HOLD)? {
        assert!(!has_hold(&tree), "{name}: {}", tree["jobs"][PRODUCER]);
    }
    let hosted_spelling_enabled = with_line("runner = 'ubuntu-26.04'\nhold = true\n");
    for (name, tree) in guard_trees(&hosted_spelling_enabled, HOLD)? {
        assert!(has_hold(&tree), "{name}: {}", tree["jobs"][PRODUCER]);
    }
    let disabled = with_line("hold = false\n");
    for (name, tree) in guard_trees(&disabled, HOLD)? {
        assert!(!has_hold(&tree), "{name}: {}", tree["jobs"][PRODUCER]);
    }
    Ok(())
}

#[test]
fn a_hold_key_written_below_the_helper_that_reads_it_is_refused() -> TestResult {
    for hold in ["hold = true\n", "hold = false\n"] {
        let config = with_line(hold);
        let view = pinned(ci_view(&["Cargo.toml"], &config)?, BEFORE_HOLD)?;
        let error = expected_files(&view)
            .err()
            .ok_or_else(|| format!("accepted {hold} at {BEFORE_HOLD}"))?;
        assert!(
            matches!(
                error,
                velnor_gen::GenerateError::ConfigKeyHelperTooOld {
                    key: "private_sources.hold",
                    first: (0, 1, 144),
                    ..
                }
            ),
            "{hold}: {error}"
        );
    }
    Ok(())
}

#[test]
fn a_hold_key_does_not_add_a_hold_on_ubuntu_slim_or_in_preview() -> TestResult {
    let slim = with_line("runner = 'ubuntu-slim'\nhold = true\n");
    let mut files = expected_files(&pinned(ci_view(&["Cargo.toml"], &slim)?, HOLD)?)?;
    let tree = document(&files.remove(&WORKFLOW_PATH).ok_or("no ci.yml")?)?;
    let producer = &tree["jobs"][PRODUCER];
    assert_eq!(producer["runs-on"], "ubuntu-slim");
    assert!(running(producer, "sources seal ").is_some());
    assert!(running(producer, "sources hold ").is_none(), "{producer}");
    let mut files = expected_files(&family_with("[preview]\n", &with_line("hold = true\n"))?)?;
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
