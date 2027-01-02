// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    HAND_WRITTEN, WORKFLOW, configured, fixture, generated, hand_written, resealed, text,
};
use crate::facts::TestResult;
use crate::io_git::git;

#[test]
fn policy_checks_a_generated_workflow_on_its_rendered_replacement() -> TestResult {
    let fixture = fixture()?;
    generated(&fixture)?;
    let original = fixture.read(WORKFLOW)?;
    let forged = resealed(&original, |body| {
        body.replacen(
            "    steps:\n",
            "    steps:\n      - run: bunx prettier --check .\n",
            1,
        )
    })?;
    assert!(forged.contains("prettier"));
    fixture.write(WORKFLOW, &forged)?;
    let output = fixture.velnor_gen("check")?;
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(1), "{stderr}");
    assert!(stderr.contains(WORKFLOW), "{stderr}");
    assert!(!stderr.contains("prettier"), "{stderr}");
    Ok(())
}

#[test]
fn policy_checks_a_non_generated_workflow_as_it_is() -> TestResult {
    let fixture = fixture()?;
    configured(&fixture, Some(HAND_WRITTEN))?;
    hand_written(&fixture)?;
    generated(&fixture)?;
    fixture.write(
        HAND_WRITTEN,
        "name: Image\non: pull_request\njobs:\n  fmt:\n    timeout-minutes: 10\n    steps:\n      - run: bunx prettier --check .\n",
    )?;
    git(&fixture.repo(), &["add", HAND_WRITTEN])?;
    let output = fixture.velnor_gen("check")?;
    let stderr = text(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{stderr}");
    assert!(stderr.contains(HAND_WRITTEN), "{stderr}");
    assert!(stderr.contains("prettier"), "{stderr}");
    Ok(())
}
