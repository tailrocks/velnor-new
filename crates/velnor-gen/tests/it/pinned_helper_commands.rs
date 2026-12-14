// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, error::Error};

use velnor_gen::{GenerateError, expected_files};
use velnor_model::{RepoPath, WORKFLOWS_CONFIG_PATH};

use crate::release_fixture::{LOCK, release_view};

fn generate(version: &str) -> Result<BTreeMap<RepoPath, String>, GenerateError> {
    let config = r#"[[workflow]]
file = "checks"
name = "CI"

[[workflow.job]]
id = "check"
helper = true

[[workflow.job.step]]
name = "Check runner drift"
run = "velnor-ci runner-drift"
"#;
    let mut view = release_view(&[], None).unwrap_or_else(|e| unreachable!("{e}"));
    view.files
        .insert(WORKFLOWS_CONFIG_PATH, config.as_bytes().to_vec());
    view.files.insert(
        RepoPath::new(".velnor/rust-ci.lock").unwrap_or_else(|e| unreachable!("{e}")),
        LOCK.replace("0.1.81", version).into_bytes(),
    );
    expected_files(&view)
}

#[test]
fn declared_helper_commands_follow_the_pinned_release() -> Result<(), Box<dyn Error>> {
    let refusal = generate("0.1.116").expect_err("runner-drift is absent from helper 0.1.116");
    assert!(matches!(refusal, GenerateError::Workflows(_)));
    let files = generate("0.1.117")?;
    assert!(files.contains_key(&RepoPath::new(".github/workflows/checks.yml")?));
    Ok(())
}
