// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoPath;
use velnor_render::Rule;

use crate::declared_fixture::{TestResult, workflow};
use crate::release_fixture::{pin_at_least, release_view};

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
    pin_at_least(&mut view, "0.1.112")?;
    match expected_files(&view) {
        Ok(_) => Ok(None),
        Err(GenerateError::Rules(violations)) => Ok(Some(
            violations
                .into_iter()
                .map(|violation| violation.rule)
                .collect(),
        )),
        Err(other) => Err(other.to_string().into()),
    }
}

#[test]
fn a_job_that_mints_the_app_token_takes_no_matrix() -> TestResult {
    let mint = MINT.replace('"', "\\\"");
    for (labels, legs) in [
        (
            "{ \"ubuntu-26.04-scale-set\" = false, \"velnor-arm\" = false }",
            "[\"ubuntu-26.04-scale-set\", \"velnor-arm\"]",
        ),
        (
            "{ \"ubuntu-26.04\" = true, \"ubuntu-26.04-scale-set\" = false }",
            "[\"ubuntu-26.04\", \"ubuntu-26.04-scale-set\"]",
        ),
    ] {
        let found = violations(&matrix_job(labels, legs, &mint))?;
        assert!(
            found.is_some_and(|rules| rules.contains(&Rule::SecretJobMatrix)),
            "{labels}"
        );
    }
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
