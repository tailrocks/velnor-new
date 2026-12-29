// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use std::collections::BTreeMap;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{HelperVersion, RELEASE_WORKFLOW_PATH, RepoPath, RepoView};

use velnor_rust::{CONFIG_PATH, LOCK_PATH};

use crate::private_sources::section_at;
use crate::release_fixture::{APP, APP_MINT_FLOOR, LOCK, release_view};
use crate::release_token_order::builds_take_the_token_before_untrusted_steps;
use crate::release_token_pin::{Rendered, rendered_view};
use crate::yaml_tree::document;

type TestResult = Result<(), Box<dyn Error>>;

const BINARY: &str = "[[binaries]]\npackage = \"app\"\nplatforms = [\"linux-x64\"]\n";

fn floor() -> String {
    APP_MINT_FLOOR.to_owned()
}

fn release_view_at(helper: &str, private: bool) -> Result<RepoView, Box<dyn Error>> {
    let mut view = release_view(&[APP], Some(BINARY))?;
    let section = if private { section_at(helper) } else { "" };
    view.files.insert(
        CONFIG_PATH,
        format!("full_run = \"off\"\n{section}").into_bytes(),
    );
    view.files
        .insert(LOCK_PATH, LOCK.replace("0.1.81", helper).into_bytes());
    Ok(view)
}

fn release_files(
    helper: &str,
    private: bool,
) -> Result<BTreeMap<RepoPath, String>, Box<dyn Error>> {
    Ok(expected_files(&release_view_at(helper, private)?)?)
}

pub(crate) fn rendered_release_at(helper: &str, private: bool) -> Result<Rendered, Box<dyn Error>> {
    rendered_view(&release_view_at(helper, private)?, &RELEASE_WORKFLOW_PATH)
}

pub(crate) fn release_at(helper: &str, private: bool) -> Result<serde_json::Value, Box<dyn Error>> {
    let mut files = release_files(helper, private)?;
    let text = files
        .remove(&RELEASE_WORKFLOW_PATH)
        .ok_or("no release.yml")?;
    Ok(document(&text)?)
}

fn release(private: bool) -> Result<serde_json::Value, Box<dyn Error>> {
    release_at(&floor(), private)
}

#[test]
fn every_job_of_a_private_sources_release_is_bound_to_the_scheduled_commit() -> TestResult {
    let tree = release_at(&floor(), true)?;
    for (id, job) in tree["jobs"].as_object().ok_or("no jobs")? {
        let condition = job["if"].as_str().ok_or("no if")?;
        assert!(
            condition.contains("github.event.workflow_run.head_sha == github.sha"),
            "{id}: {condition}"
        );
    }
    Ok(())
}

#[test]
fn a_release_plz_release_with_private_sources_needs_a_helper_that_mints_the_release_token()
-> TestResult {
    let below = HelperVersion::new("0.1.111")?;
    assert_eq!(
        release_files("0.1.111", true)
            .err()
            .and_then(|error| error.downcast::<GenerateError>().ok())
            .map(|error| *error),
        Some(GenerateError::PrivateSourcesHelperTooOld(below))
    );
    assert!(release_files(&floor(), true).is_ok());
    Ok(())
}

#[test]
fn a_release_plz_private_sources_build_job_takes_its_token_before_any_untrusted_step_at_the_floor()
-> TestResult {
    builds_take_the_token_before_untrusted_steps(&rendered_release_at(&floor(), true)?)
}

fn steps(tree: &serde_json::Value, job: &str) -> Result<Vec<serde_json::Value>, Box<dyn Error>> {
    Ok(tree["jobs"][job]["steps"]
        .as_array()
        .ok_or("no steps")?
        .clone())
}

fn build_index(steps: &[serde_json::Value]) -> Result<usize, Box<dyn Error>> {
    steps
        .iter()
        .position(|step| {
            step["run"]
                .as_str()
                .is_some_and(|run| run.contains("-- cargo "))
        })
        .ok_or_else(|| "no cargo build".into())
}

#[test]
fn a_release_build_fetches_the_private_sources_before_an_offline_build() -> TestResult {
    let tree = release(true)?;
    let steps = steps(&tree, "build-app-linux-x64")?;
    let build = build_index(&steps)?;
    let token = steps
        .iter()
        .position(|step| step["id"] == "private-token")
        .ok_or("no token step")?;
    let fetch = steps
        .iter()
        .position(|step| {
            step["run"]
                .as_str()
                .is_some_and(|run| run.starts_with("velnor-ci fetch "))
        })
        .ok_or("no fetch step")?;
    let check = steps
        .iter()
        .position(|step| {
            step["run"]
                .as_str()
                .is_some_and(|run| run.contains("\"$CHECKED_OUT\" = \"$COMMIT\""))
        })
        .ok_or("no same-commit check")?;
    assert!(
        check < token && token + 1 == fetch && fetch < build,
        "{steps:?}"
    );
    assert_eq!(
        steps[fetch]["run"],
        "velnor-ci fetch --manifest-path Cargo.toml"
    );
    let command = steps[build]["run"].as_str().ok_or("no command")?;
    assert!(command.contains(" --locked --offline "), "{command}");
    Ok(())
}

#[test]
fn a_private_sources_release_renders_no_app_token_action_for_the_private_token() -> TestResult {
    let files = release_files("0.1.114", true)?;
    let text = files.get(&RELEASE_WORKFLOW_PATH).ok_or("no release.yml")?;
    assert!(!text.contains("create-github-app-token"), "{text}");
    let at_the_floor = release(true)?["jobs"]["build-app-linux-x64"].to_string();
    assert!(!at_the_floor.contains("create-github-app-token"), "{at_the_floor}");
    Ok(())
}

#[test]
fn the_release_token_reaches_only_the_fetch_step_and_is_not_gated_on_a_pull_request() -> TestResult
{
    let tree = release(true)?;
    for (id, job) in tree["jobs"].as_object().ok_or("no jobs")? {
        let all = job["steps"].as_array().cloned().unwrap_or_default();
        let builds = id.starts_with("build-");
        for step in &all {
            let rendered = step.to_string();
            let token = step["id"] == "private-token";
            let fetch = step["run"]
                .as_str()
                .is_some_and(|run| run.starts_with("velnor-ci fetch "));
            let backstop = step["name"] == "Revoke the private sources token"
                && step["run"] == "velnor-ci revoke-token";
            assert_eq!(
                rendered.contains("private-token"),
                builds && (token || fetch || backstop),
                "{id}: {rendered}"
            );
            assert_eq!(
                rendered.contains("DEPS_APP_PRIVATE_KEY"),
                builds && token,
                "{id}: {rendered}"
            );
            if token {
                assert!(step.get("if").is_none(), "{rendered}");
            }
        }
    }
    Ok(())
}

#[test]
fn a_release_without_private_sources_builds_as_before() -> TestResult {
    let tree = release(false)?;
    let steps = steps(&tree, "build-app-linux-x64")?;
    let command = steps[build_index(&steps)?]["run"]
        .as_str()
        .ok_or("no command")?
        .to_owned();
    assert!(!command.contains("--offline"), "{command}");
    assert!(steps.iter().all(|step| step["id"] != "private-token"));
    Ok(())
}
