// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;

use velnor_model::{PRIVATE_HANDOFF_HELPER, RELEASE_WORKFLOW_PATH};
use crate::release_fixture::APP_MINT_FLOOR;

use super::release_tag_push_cargo_config::{
    handoff_tag_push_holds_the_key_and_token_only_in_the_producer, holders_without_release_plz,
    token_comes_before_untrusted_steps,
};
use crate::golden::{sample_dirs, samples};
use crate::trust_configs::{handoff_pin, pin};
use crate::io_trust_window::verdict;
use crate::release_yml_private::release_at;

type TestResult = Result<(), Box<dyn Error>>;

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
fn a_private_sources_token_holder_takes_its_token_before_any_untrusted_step_at_the_floor_and_the_pin()
-> TestResult {
    token_comes_before_untrusted_steps("tag-push-floor", APP_MINT_FLOOR)?;
    token_comes_before_untrusted_steps("tag-push-pin", &pin()?)
}

#[test]
fn a_release_plz_private_sources_token_holder_takes_its_token_before_any_untrusted_step_at_the_pin()
-> TestResult {
    verdict("release-plz-pin", &release_at(&pin()?, true)?)?;
    Ok(())
}

#[test]
fn a_handoff_keyed_tag_push_release_holds_the_key_and_token_only_in_the_private_sources_job()
-> TestResult {
    handoff_tag_push_holds_the_key_and_token_only_in_the_producer(&handoff_pin())
}

#[test]
fn a_handoff_keyed_release_plz_release_holds_the_key_and_token_only_in_the_private_sources_job()
-> TestResult {
    verdict("release-plz-handoff", &release_at(&handoff_pin(), true)?)?;
    Ok(())
}

#[test]
fn the_snapshot_refuses_a_release_without_the_handoff_producer_job() -> TestResult {
    let below = format!("0.1.{}", PRIVATE_HANDOFF_HELPER.2 - 1);
    let refusal = verdict("release-plz-handoff", &release_at(&below, true)?).err().ok_or("accepted")?;
    assert!(refusal.starts_with("release-plz-handoff: "), "{refusal}");
    Ok(())
}

fn refused_after(mutate: impl FnOnce(&mut serde_json::Value)) -> Result<String, Box<dyn Error>> {
    let mut workflow = release_at(&handoff_pin(), true)?;
    mutate(&mut workflow);
    Ok(verdict("release-plz-handoff", &workflow).err().ok_or("the mutated workflow was accepted")?)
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
    assert!(refusal.contains("job private-sources: steps differ from the committed snapshot"), "{refusal}");
    Ok(())
}
