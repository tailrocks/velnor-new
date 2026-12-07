// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::handoff_recipients::encode_public;

use super::fixture;
use super::waiting::minutes_ago;
use super::world::{TestResult, recipients, stderr, zip_of};

fn seal_a(f: &super::Fixture) -> Result<std::process::Output, Box<dyn std::error::Error>> {
    f.world.seal(
        &f.sealer,
        &recipients(&[("test-a", "test-a", 30, &[0])]),
        &["--asset", &f.asset],
    )
}

#[test]
fn handoff_a_key_that_only_another_jobs_step_names_is_never_used_for_this_job() -> TestResult {
    let f = fixture("handoff-other-jobs-key")?;
    let hostile = encode_public(&[5_u8; 32]);
    f.world
        .server
        .set_job("test-a", "in_progress", None, Some(&minutes_ago(20)));
    f.world.server.set_steps("test-a", &["Check out"], 0);
    f.world
        .server
        .set_job("test-b", "in_progress", None, Some(&minutes_ago(1)));
    f.world
        .server
        .set_steps("test-b", &[&format!("velnor-key {hostile}")], 0);
    let output = seal_a(&f)?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("no public key"),
        "{}",
        stderr(&output)
    );
    assert!(!f.world.server.has_artifact("velnor-sources-test-a-1"));
    Ok(())
}

#[test]
fn handoff_a_key_artifact_is_ignored() -> TestResult {
    let f = fixture("handoff-key-artifact")?;
    let hostile = encode_public(&[5_u8; 32]);
    f.world
        .server
        .set_job("test-a", "in_progress", None, Some(&minutes_ago(20)));
    f.world.server.set_steps("test-a", &["Check out"], 0);
    f.world.server.put_artifact(
        "velnor-key-test-a-1",
        zip_of(&[("public.key", hostile.as_bytes())]),
    );
    let output = seal_a(&f)?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("no public key"),
        "{}",
        stderr(&output)
    );
    assert!(!f.world.server.has_artifact("velnor-sources-test-a-1"));
    Ok(())
}

#[test]
fn handoff_a_pending_velnor_key_step_under_its_template_name_is_waited_for() -> TestResult {
    let f = fixture("handoff-pending-step")?;
    let key = encode_public(&f.public);
    f.world.server.set_early_steps(
        "test-a",
        &[
            "Check out",
            "pending:velnor-key ${{ steps.velnor_key.outputs.public }}",
        ],
    );
    f.world
        .server
        .set_steps("test-a", &["Check out", &format!("velnor-key {key}")], 2);
    f.sealed()?;
    assert!(f.world.server.has_artifact("velnor-sources-test-a-1"));
    assert!(f.world.server.count("jobs") >= 2);
    Ok(())
}

#[test]
fn handoff_two_jobs_with_the_recipients_name_fail_that_copy() -> TestResult {
    let f = fixture("handoff-same-name")?;
    let key = encode_public(&f.public);
    f.world
        .server
        .add_job("test-a", "in_progress", None, Some(&minutes_ago(1)));
    f.world
        .server
        .set_steps("test-a", &[&format!("velnor-key {key}")], 0);
    let output = seal_a(&f)?;
    assert!(!output.status.success());
    assert!(
        stderr(&output).contains("2 jobs are named"),
        "{}",
        stderr(&output)
    );
    assert!(!f.world.server.has_artifact("velnor-sources-test-a-1"));
    Ok(())
}

#[test]
fn handoff_a_duplicated_or_invalid_key_step_fails_that_copy() -> TestResult {
    let f = fixture("handoff-bad-step")?;
    let key = encode_public(&f.public);
    let named = format!("velnor-key {key}");
    for (steps, wanted) in [
        (vec![named.as_str(), named.as_str()], "2 steps are named"),
        (vec!["velnor-key not-a-key"], "valid public key"),
        (vec!["velnor-key"], "valid public key"),
        (
            vec!["velnor-key AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"],
            "low-order",
        ),
    ] {
        f.world.server.set_steps("test-a", &steps, 0);
        let output = seal_a(&f)?;
        assert!(!output.status.success(), "{steps:?}");
        assert!(
            stderr(&output).contains(wanted),
            "{steps:?}: {}",
            stderr(&output)
        );
        assert!(!f.world.server.has_artifact("velnor-sources-test-a-1"));
    }
    Ok(())
}
