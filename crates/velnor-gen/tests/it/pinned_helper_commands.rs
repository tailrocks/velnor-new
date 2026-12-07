// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, error::Error};

use velnor_gen::expected_files;
use velnor_model::{RepoPath, WORKFLOWS_CONFIG_PATH};

use crate::release_fixture::{LOCK, release_view};

fn generate(version: &str) -> Result<BTreeMap<RepoPath, String>, Box<dyn Error>> {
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
    let mut view = release_view(&[], None)?;
    view.files
        .insert(WORKFLOWS_CONFIG_PATH, config.as_bytes().to_vec());
    view.files.insert(
        RepoPath::new(".velnor/rust-ci.lock")?,
        LOCK.replace("0.1.81", version).into_bytes(),
    );
    Ok(expected_files(&view)?)
}

#[test]
fn declared_helper_commands_follow_the_pinned_release() -> Result<(), Box<dyn Error>> {
    let refusal = generate("0.1.116").expect_err("runner-drift is absent from helper 0.1.116");
    assert_eq!(
        refusal.to_string(),
        concat!(
            ".velnor/workflows.toml: job check runs velnor-ci \"runner-drift\", ",
            "which the pinned velnor-ci ",
            "0.1.116 does not have; it first appears in 0.1.117"
        )
    );
    let files = generate("0.1.117")?;
    assert!(files.contains_key(&RepoPath::new(".github/workflows/checks.yml")?));
    Ok(())
}
