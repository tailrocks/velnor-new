// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoPath;
use velnor_render::Rule;

use super::{ONLY, declared, refused};
use crate::facts::TestResult;

fn mint(runner: &str) -> String {
    format!(
        r#"
[[workflow]]
file = "mint"
name = "Mint"
runner = "{runner}"

[workflow.on.pull_request]
types = ["opened", "synchronize"]

[[workflow.job]]
id = "tag"
timeout_minutes = 5
helper = true
permissions = {{ contents = "read" }}

[[workflow.job.step]]
name = "Mint"
run = "velnor-ci app-token --owner=\"$OWNER\" --repository=\"$REPOSITORY\" --permission=contents:write"
"#
    )
}

#[test]
fn a_reusable_job_that_holds_the_app_token_runs_on_a_ubuntu_pool_without_an_arch_word() -> TestResult
{
    let files = expected_files(&declared(ONLY, &mint("ubuntu-26.04-scale-set"))?)?;
    assert!(files.contains_key(&RepoPath::new(".github/workflows/mint.yml")?));
    Ok(())
}

#[test]
fn a_root_declared_os_does_not_lift_a_reusable_job_that_holds_the_app_token() -> TestResult {
    let config = "runner = 'velnor-box'\nos = 'linux'\nself_hosted_only = true\n";
    let violations = match refused(&declared(config, &mint("velnor-box"))?)? {
        GenerateError::Rules(violations) => violations,
        other => return Err(format!("{other}").into()),
    };
    let wanted = Rule::TokenJobRunnerNotX64("velnor-box".to_owned());
    assert!(
        violations.iter().any(|violation| violation.rule == wanted),
        "{violations:?}"
    );
    Ok(())
}

#[test]
fn a_declared_matrix_job_that_holds_the_app_key_is_refused() -> TestResult {
    let config = mint("ubuntu-26.04-scale-set")
        .replace(
            "helper = true\n",
            "helper = true\nrunner = \"${{ matrix.runner }}\"\nrunner_labels = { \"ubuntu-26.04-scale-set\" = false, \"velnor-mac-box\" = false }\n",
        )
        .replace(
            "[[workflow.job.step]]",
            "[workflow.job.matrix]\naxes = { runner = [\"ubuntu-26.04-scale-set\", \"velnor-mac-box\"] }\n\n[[workflow.job.step]]",
        );
    let violations = match refused(&declared(ONLY, &config)?)? {
        GenerateError::Rules(violations) => violations,
        other => return Err(format!("{other}").into()),
    };
    assert!(
        violations
            .iter()
            .any(|violation| violation.rule == Rule::SecretJobMatrix),
        "{violations:?}"
    );
    Ok(())
}
