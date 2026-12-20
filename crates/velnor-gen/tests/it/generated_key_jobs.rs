// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_render::Rule;

use crate::facts::TestResult;
use crate::image_workflow::sample;
use crate::private_base_caches::GIT_LOCK;
use crate::private_sources::{SECTION, private_repo};

#[test]
fn the_generated_workflows_that_hold_the_app_key_pass_the_rules_of_a_key_job() -> TestResult {
    let mut key_jobs_that_write_output = false;
    for name in [
        "release-app-helper-mint",
        "release-bin",
        "release-bin-family",
        "image-private-handoff",
        "private-deps",
    ] {
        let files = expected_files(&sample(name)?).map_err(|error| format!("{name}: {error}"))?;
        key_jobs_that_write_output |= files
            .values()
            .any(|text| text.contains("GITHUB_OUTPUT") && text.contains("app-token"));
    }
    assert!(key_jobs_that_write_output);
    Ok(())
}

#[test]
fn a_trusted_runner_of_a_job_that_holds_the_app_key_must_name_linux_x64() -> TestResult {
    for label in ["linux-trusted", "linux-m1-trusted", "ubuntu-m2-trusted"] {
        let config = format!(
            "runner = 'ubuntu-x64-pool'\nhosted = false\ntrusted_runner = '{label}'\n{SECTION}"
        );
        let mut repo = private_repo(&["Cargo.toml"], &config, "0.1.120")?;
        repo.files.insert(
            velnor_model::RepoPath::new("Cargo.lock")?,
            GIT_LOCK.as_bytes().to_vec(),
        );
        let error = expected_files(&repo).err().ok_or("accepted")?;
        assert!(
            matches!(&error, GenerateError::Rules(violations) if violations.iter().any(|violation| {
                violation.rule == Rule::TokenJobRunnerNotX64(label.to_owned())
            })),
            "{label}: {error}"
        );
    }
    Ok(())
}

fn declared_key_job(label: &str) -> Result<Result<(), GenerateError>, Box<dyn std::error::Error>> {
    let mint = "velnor-ci app-token --owner=\\\"$OWNER\\\" --repository=\\\"$REPOSITORY\\\" --permission=contents:write";
    let config = crate::declared_fixture::workflow(
        &format!("runner = \"ubuntu-x64-pool\"\ntrusted_runner = \"{label}\""),
        "[workflow.on.push]\nbranches = [\"main\"]\n",
        &format!(
            "\n[[workflow.job]]\nid = \"tag\"\nhelper = true\npermissions = {{ contents = \"read\" }}\n\n[[workflow.job.step]]\nname = \"Step\"\nrun = \"{mint}\"\n"
        ),
    );
    let mut view = crate::release_fixture::release_view(&[], None)?;
    view.files.insert(
        velnor_model::RepoPath::new(".velnor/workflows.toml")?,
        config.into_bytes(),
    );
    crate::release_fixture::pin_at_least(&mut view, "0.1.112")?;
    Ok(expected_files(&view).map(drop))
}

#[test]
fn a_declared_key_job_refuses_a_trusted_runner_that_does_not_name_linux_x64() -> TestResult {
    for label in ["ubuntu-x86-trusted", "linux-x86-trusted"] {
        let outcome = declared_key_job(label)?;
        assert!(
            matches!(outcome, Err(GenerateError::Workflows(_))),
            "{label}: {outcome:?}"
        );
    }
    let outcome = declared_key_job("linux-trusted")?;
    assert!(
        matches!(&outcome, Err(GenerateError::Rules(violations)) if violations.iter().any(|violation| {
            violation.rule == Rule::TokenJobRunnerNotX64("linux-trusted".to_owned())
        })),
        "{outcome:?}"
    );
    Ok(())
}
