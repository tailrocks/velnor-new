// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::GenerateError;
use velnor_render::{Rule, RuleViolation};
use velnor_rust::CONFIG_PATH;

use super::{edit, refused, release, self_hosted_image_repo};
use crate::facts::TestResult;

fn violations(error: GenerateError) -> Result<Vec<RuleViolation>, String> {
    match error {
        GenerateError::Rules(violations) => Ok(violations),
        other => Err(format!("{other}")),
    }
}

#[test]
fn a_declared_os_never_lifts_the_label_rule_of_a_job_that_holds_the_app_token() -> TestResult {
    let root = "runner = 'ubuntu-26.04-scale-set'\nos = 'linux'\n";
    for label in [
        "velnor-box",
        "velnor-graviton",
        "velnor-m2",
        "velnor-winbox",
        "velnor-xarm64",
    ] {
        let mut view = release("")?;
        edit(
            &mut view,
            &CONFIG_PATH,
            root,
            &format!("runner = '{label}'\nos = 'linux'\n"),
        )?;
        let found = violations(refused(&view)?)?;
        for job in ["release-pr", "tag"] {
            assert!(
                found.iter().any(|violation| violation.job == job),
                "{label} {job}: {found:?}"
            );
        }
    }
    Ok(())
}

#[test]
fn a_root_label_that_names_no_arch_is_refused_for_the_token_jobs_even_with_a_declared_os()
-> TestResult {
    let root = "runner = 'ubuntu-26.04-scale-set'\nos = 'linux'\n";
    for (label, wanted) in [
        (
            "velnor-box",
            Rule::TokenJobRunnerNotX64("velnor-box".to_owned()),
        ),
        (
            "velnor-winbox",
            Rule::SelfHostedPoolNotX64("velnor-winbox".to_owned()),
        ),
    ] {
        let mut view = release("")?;
        edit(
            &mut view,
            &CONFIG_PATH,
            root,
            &format!("runner = '{label}'\nos = 'linux'\n"),
        )?;
        let found = violations(refused(&view)?)?;
        assert!(
            found
                .iter()
                .any(|violation| violation.job == "tag" && violation.rule == wanted),
            "{label}: {found:?}"
        );
    }
    Ok(())
}

#[test]
fn a_credential_runner_off_the_root_label_is_refused_as_a_pool_that_is_not_linux_x64() -> TestResult
{
    let mut view = release("")?;
    edit(
        &mut view,
        &CONFIG_PATH,
        "runner = 'ubuntu-26.04-scale-set'\nos = 'linux'\n",
        "runner = 'ubuntu-26.04-scale-set'\nos = 'linux'\ncredential_runner = 'velnor-box'\n",
    )?;
    let wanted = Rule::SelfHostedPoolNotX64("velnor-box".to_owned());
    let found = violations(refused(&view)?)?;
    assert!(
        found.iter().any(|violation| violation.rule == wanted),
        "{found:?}"
    );
    Ok(())
}

#[test]
fn a_declared_os_does_not_lift_the_private_sources_job_that_shares_the_root_label() -> TestResult {
    let mut view = self_hosted_image_repo()?;
    edit(
        &mut view,
        &CONFIG_PATH,
        "runner = \"ubuntu-26.04-scale-set\"\nos = 'linux'\n",
        "runner = 'velnor-box'\nos = 'linux'\n",
    )?;
    edit(
        &mut view,
        &CONFIG_PATH,
        "[private_sources]\nrunner = 'ubuntu-26.04-scale-set'\n",
        "[private_sources]\nrunner = 'velnor-box'\n",
    )?;
    let wanted = Rule::TokenJobRunnerNotX64("velnor-box".to_owned());
    let found = violations(refused(&view)?)?;
    assert!(
        found
            .iter()
            .any(|violation| violation.job == "private-sources" && violation.rule == wanted),
        "{found:?}"
    );
    Ok(())
}
