// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoPath;
use velnor_render::Rule;

use super::{ONLY, declared, refused};
use crate::facts::TestResult;

const MINT: &str = r#"
[[workflow]]
file = "mint"
name = "Mint"
runner = "ubuntu-26.04-scale-set"

[workflow.on.pull_request]
types = ["opened", "synchronize"]

[[workflow.job]]
id = "tag"
timeout_minutes = 5
helper = true
permissions = { contents = "read" }

[[workflow.job.step]]
name = "Mint"
run = "velnor-ci app-token --owner=\"$OWNER\" --repository=\"$REPOSITORY\" --permission=contents:write"
"#;

const POOL: &str = "ubuntu-26.04-scale-set";

#[test]
fn a_reusable_job_that_holds_the_app_token_runs_on_a_root_declared_linux() -> TestResult {
    let files = expected_files(&declared(ONLY, MINT)?)?;
    assert!(files.contains_key(&RepoPath::new(".github/workflows/mint.yml")?));
    Ok(())
}

#[test]
fn a_reusable_job_that_holds_the_app_token_is_refused_on_a_root_with_no_declared_os() -> TestResult
{
    let config = format!("runner = '{POOL}'\nself_hosted_only = true\n");
    let violations = match refused(&declared(&config, MINT)?)? {
        GenerateError::Rules(violations) => violations,
        other => return Err(format!("{other}").into()),
    };
    let wanted = Rule::TokenJobRunnerNotX64(POOL.to_owned());
    assert!(
        violations.iter().any(|violation| violation.rule == wanted),
        "{violations:?}"
    );
    Ok(())
}
