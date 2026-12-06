// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::path::Path;

use velnor_model::RELEASE_WORKFLOW_PATH;
use velnor_render::RELEASE_HELPER_MINT;

use super::release_tag_push_cargo_config::{
    holders_without_release_plz, token_comes_before_untrusted_steps,
};
use crate::golden::{sample_dirs, samples};
use crate::release_token_order::builds_take_the_token_before_untrusted_steps;
use crate::release_yml_private::release_at;

type TestResult = Result<(), Box<dyn Error>>;

fn pin() -> Result<String, Box<dyn Error>> {
    let lock = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.velnor/rust-ci.lock"),
    )?;
    lock.lines()
        .find_map(|line| line.strip_prefix("version = \"")?.strip_suffix('"'))
        .map(str::to_owned)
        .ok_or_else(|| "no version in the helper lock".into())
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
    let (major, minor, patch) = RELEASE_HELPER_MINT;
    token_comes_before_untrusted_steps(&format!("{major}.{minor}.{patch}"))?;
    token_comes_before_untrusted_steps(&pin()?)
}

#[test]
fn a_release_plz_private_sources_build_job_takes_its_token_before_any_untrusted_step_at_the_pin()
-> TestResult {
    builds_take_the_token_before_untrusted_steps(&release_at(&pin()?, true)?)
}
