// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;

use velnor_model::{PRIVATE_HANDOFF_HELPER, RELEASE_WORKFLOW_PATH};
use crate::release_fixture::APP_MINT_FLOOR;
use crate::step_refs_sweep::gate_patch;

use super::release_tag_push_cargo_config::{
    handoff_tag_push_holds_the_key_and_token_only_in_the_producer, holders_without_release_plz,
    token_comes_before_untrusted_steps,
};
use crate::golden::{sample_dirs, samples};
use crate::release_token_order::{
    builds_take_the_token_before_untrusted_steps,
    handoff_holds_the_key_and_token_only_in_the_private_sources_job,
};
use crate::release_yml_private::release_at;

type TestResult = Result<(), Box<dyn Error>>;

fn pin() -> Result<String, Box<dyn Error>> {
    Ok(format!("0.1.{}", gate_patch("release_app_slug")?))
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
    token_comes_before_untrusted_steps(APP_MINT_FLOOR)?;
    token_comes_before_untrusted_steps(&pin()?)
}

#[test]
fn a_release_plz_private_sources_build_job_takes_its_token_before_any_untrusted_step_at_the_pin()
-> TestResult {
    builds_take_the_token_before_untrusted_steps(&release_at(&pin()?, true)?)
}

fn handoff_pin() -> String {
    format!("0.1.{}", PRIVATE_HANDOFF_HELPER.2)
}

#[test]
fn a_handoff_keyed_tag_push_release_holds_the_key_and_token_only_in_the_private_sources_job()
-> TestResult {
    handoff_tag_push_holds_the_key_and_token_only_in_the_producer(&handoff_pin())
}

#[test]
fn a_handoff_keyed_release_plz_release_holds_the_key_and_token_only_in_the_private_sources_job()
-> TestResult {
    handoff_holds_the_key_and_token_only_in_the_private_sources_job(&release_at(
        &handoff_pin(),
        true,
    )?)
}

#[test]
fn the_pre_handoff_shape_is_not_the_handoff_shape() -> TestResult {
    let below = format!("0.1.{}", PRIVATE_HANDOFF_HELPER.2 - 1);
    assert!(
        handoff_holds_the_key_and_token_only_in_the_private_sources_job(&release_at(&below, true)?)
            .is_err()
    );
    Ok(())
}
