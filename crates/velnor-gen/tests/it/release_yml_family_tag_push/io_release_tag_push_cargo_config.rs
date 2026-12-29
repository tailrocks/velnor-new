// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;

use velnor_model::RELEASE_WORKFLOW_PATH;
use velnor_model::helper_gates::{VERDICT_RECORD_HELPER, PRIVATE_HANDOFF_HELPER};
use crate::release_fixture::RELEASE_HELPER_FLOOR;
use crate::step_refs_sweep::gate_patch;

use super::release_tag_push_cargo_config::{
    handoff_tag_push_holds_the_key_and_token_only_in_the_producer,
    holders_without_release_plz,
    token_comes_before_untrusted_steps,
};
use crate::golden::{sample_dirs, samples};
use crate::release_token_order::{
    builds_take_the_token_before_untrusted_steps,
    handoff_holds_the_key_and_token_only_in_the_private_sources_job,
};
use crate::release_yml_private::rendered_release_at;

type TestResult = Result<(), Box<dyn Error>>;

fn pin() -> Result<String, Box<dyn Error>> {
    Ok(format!("0.1.{}", gate_patch("release_app_slug")?.max(VERDICT_RECORD_HELPER.patch())))
}

#[test]
fn no_job_that_holds_a_secret_or_write_permission_checks_out_or_installs_tools() -> TestResult {
    let mut checked = 0;
    let mut holders = 0;
    for sample in sample_dirs(&samples())? {
        let path = sample
            .join("expected")
            .join(RELEASE_WORKFLOW_PATH.as_str());
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        if let Some(found) = holders_without_release_plz(&text)? {
            checked += 1;
            holders += found;
        }
    }
    assert!(checked >= 2 && holders >= checked);
    Ok(())
}

#[test]
fn a_private_sources_build_job_takes_its_token_before_any_untrusted_step_at_the_floor_and_the_pin()
-> TestResult {
    token_comes_before_untrusted_steps(RELEASE_HELPER_FLOOR)?;
    token_comes_before_untrusted_steps(&pin()?)
}

#[test]
fn a_release_plz_private_sources_build_job_takes_its_token_before_any_untrusted_step_at_the_pin()
-> TestResult {
    builds_take_the_token_before_untrusted_steps(&rendered_release_at(&pin()?, true)?)
}

fn handoff_pin() -> String {
    let (major, minor, patch) = PRIVATE_HANDOFF_HELPER.first();
    format!("{major}.{}.{}", minor, patch.max(143))
}

#[test]
fn a_handoff_keyed_tag_push_release_holds_the_key_and_token_only_in_the_private_sources_job()
-> TestResult {
    handoff_tag_push_holds_the_key_and_token_only_in_the_producer(&handoff_pin())
}

#[test]
fn a_handoff_keyed_release_plz_release_holds_the_key_and_token_only_in_the_private_sources_job()
-> TestResult {
    handoff_holds_the_key_and_token_only_in_the_private_sources_job(&rendered_release_at(
        &handoff_pin(),
        true,
    )?)
}

#[test]
fn the_invariant_refuses_a_release_without_the_handoff_producer_job() -> TestResult {
    let mut rendered = rendered_release_at(&handoff_pin(), true)?;
    rendered.workflow["jobs"]
        .as_object_mut()
        .ok_or("no jobs")?
        .remove("private-sources");
    let refusal = handoff_holds_the_key_and_token_only_in_the_private_sources_job(&rendered)
        .err()
        .map(|e| e.to_string());
    assert_eq!(refusal.as_deref(), Some("no private-sources job"));
    Ok(())
}

fn refused_after(mutate: impl FnOnce(&mut serde_json::Value)) -> Result<String, Box<dyn Error>> {
    let mut workflow = rendered_release_at(&handoff_pin(), true)?;
    mutate(&mut workflow.workflow);
    Ok(
        handoff_holds_the_key_and_token_only_in_the_private_sources_job(&workflow)
            .err()
            .ok_or("the mutated workflow was accepted")?
            .to_string(),
    )
}

#[test]
fn a_second_command_between_the_mint_and_the_fetch_is_refused() -> TestResult {
    let refusal = refused_after(|workflow| {
        let steps = workflow["jobs"]["private-sources"]["steps"]
            .as_array_mut()
            .into_iter()
            .flatten();
        for step in steps {
            if step["run"].as_str().is_some_and(|run| run.starts_with("velnor-ci sources stage")) {
                let run = format!("{}\necho untrusted-between-mint-and-fetch", step["run"].as_str().unwrap_or_default());
                step["run"] = run.into();
            }
        }
    })?;
    assert!(refusal.starts_with("private-sources: the step "), "{refusal}");
    assert!(refusal.contains("matches no reviewed shape: the field run is"), "{refusal}");
    assert!(refusal.contains("token_shapes/steps.json"), "{refusal}");
    Ok(())
}

#[test]
fn a_secret_in_a_build_job_is_refused() -> TestResult {
    let refusal = refused_after(|workflow| {
        if let Some(steps) = workflow["jobs"]["build-app-linux-x64"]["steps"].as_array_mut() {
            steps.push(serde_json::json!({"run": "echo ${{ secrets.DEPS_APP_KEY }}"}));
        }
    })?;
    assert!(
        refusal.starts_with("build-app-linux-x64: the workflow env, defaults and permissions match no reviewed shape"),
        "{refusal}"
    );
    Ok(())
}
