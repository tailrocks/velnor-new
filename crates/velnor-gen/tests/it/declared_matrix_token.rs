// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoPath;
use velnor_render::Rule;

use crate::declared_fixture::{TestResult, workflow};
use crate::release_fixture::release_view;

const ON_PUSH: &str = "[workflow.on.push]\nbranches = [\"main\"]\n";
const MINT: &str = "velnor-ci app-token --owner=\"$OWNER\" --repository=\"$REPOSITORY\" --permission=contents:write";

fn matrix_job(labels: &str, axis_values: &str, step: &str) -> String {
    workflow(
        "",
        ON_PUSH,
        &format!(
            "\n[[workflow.job]]\nid = \"tag\"\nhelper = true\nrunner = \"${{{{ matrix.runner }}}}\"\nrunner_labels = {labels}\npermissions = {{ contents = \"read\" }}\n\n[workflow.job.matrix]\naxes = {{ runner = {axis_values} }}\n\n[[workflow.job.step]]\nname = \"Step\"\nrun = \"{step}\"\n"
        ),
    )
}

fn violations(config: &str) -> Result<Option<Vec<Rule>>, Box<dyn std::error::Error>> {
    let mut view = release_view(&[], None)?;
    view.files.insert(
        RepoPath::new(".velnor/workflows.toml")?,
        config.as_bytes().to_vec(),
    );
    match expected_files(&view) {
        Ok(_) => Ok(None),
        Err(GenerateError::Rules(violations)) => {
            Ok(Some(violations.into_iter().map(|violation| violation.rule).collect()))
        }
        Err(other) => Err(other.to_string().into()),
    }
}

fn refused(label: &str) -> Rule {
    Rule::TokenJobRunnerNotX64(label.to_owned())
}

#[test]
fn a_token_job_runs_only_on_matrix_legs_that_name_linux_x64() -> TestResult {
    let mint = MINT.replace('"', "\\\"");
    let legs = "[\"ubuntu-26.04-scale-set\", \"velnor-arm\"]";
    let config = matrix_job(
        "{ \"ubuntu-26.04-scale-set\" = false, \"velnor-arm\" = false }",
        legs,
        &mint,
    );
    assert_eq!(violations(&config)?, Some(vec![refused("velnor-arm")]));

    let hosted_arm = matrix_job(
        "{ \"ubuntu-26.04\" = true, \"ubuntu-26.04-arm\" = true }",
        "[\"ubuntu-26.04\", \"ubuntu-26.04-arm\"]",
        &mint,
    );
    assert_eq!(violations(&hosted_arm)?, Some(vec![refused("ubuntu-26.04-arm")]));

    let x64 = matrix_job(
        "{ \"ubuntu-26.04\" = true, \"ubuntu-26.04-scale-set\" = false }",
        "[\"ubuntu-26.04\", \"ubuntu-26.04-scale-set\"]",
        &mint,
    );
    assert_eq!(violations(&x64)?, None);
    Ok(())
}

#[test]
fn a_matrix_job_without_an_app_token_may_still_use_an_arm_leg() -> TestResult {
    let config = matrix_job(
        "{ \"ubuntu-26.04-scale-set\" = false, \"velnor-arm\" = false }",
        "[\"ubuntu-26.04-scale-set\", \"velnor-arm\"]",
        "echo ok",
    );
    assert_eq!(violations(&config)?, None);
    Ok(())
}
