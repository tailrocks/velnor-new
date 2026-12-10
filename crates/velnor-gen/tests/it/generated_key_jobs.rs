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
    for label in ["linux-trusted", "ubuntu-x86-trusted", "linux-x86-trusted"] {
        let config =
            format!("runner = 'ubuntu-x64-pool'\nhosted = false\ntrusted_runner = '{label}'\n{SECTION}");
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
