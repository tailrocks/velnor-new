// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_gen::{GenerateError, expected_files};
use velnor_model::RepoPath;

use crate::declared_fixture::{TestResult, refusal, workflow};
use crate::release_fixture::release_view;

const ON_PULL_REQUEST: &str = "[workflow.on.pull_request]\ntypes = [\"opened\"]\n";

fn config(steps: &str) -> String {
    workflow(
        "",
        ON_PULL_REQUEST,
        &format!("\n[[workflow.job]]\nid = \"check\"\n{steps}"),
    )
}

#[test]
fn a_declared_step_cannot_take_the_id_of_a_generated_token_step() -> TestResult {
    for id in ["private-token", "release-assets-token"] {
        let text = refusal(&config(&format!(
            "\n[[workflow.job.step]]\nid = \"{id}\"\nname = \"Mint\"\nrun = \"echo ok\"\n"
        )))?;
        assert!(
            text.contains(&format!("step id {id:?} is reserved for a generated step")),
            "{id}: {text}"
        );
    }
    Ok(())
}

fn reading(id: &str) -> String {
    config(&format!(
        "\n[[workflow.job.step]]\nid = \"prior\"\nname = \"Prior\"\nrun = \"echo ok\"\n\n[[workflow.job.step]]\nname = \"Read\"\nrun = \"echo ok\"\nenv = {{ TOKEN = \"${{{{ steps.{id}.outputs.token }}}}\" }}\n"
    ))
}

fn generated(config: &str) -> Result<Result<(), GenerateError>, Box<dyn Error>> {
    let mut view = release_view(&[], None)?;
    view.files.insert(
        RepoPath::new(".velnor/workflows.toml")?,
        config.as_bytes().to_vec(),
    );
    Ok(expected_files(&view).map(drop))
}

#[test]
fn a_declared_step_cannot_read_the_output_of_a_generated_token_step() -> TestResult {
    assert_eq!(generated(&reading("prior"))?, Ok(()));
    for id in ["private-token", "release-assets-token"] {
        let outcome = generated(&reading(id))?;
        assert!(
            matches!(outcome, Err(GenerateError::Workflows(_))),
            "{id}: {outcome:?}"
        );
    }
    Ok(())
}
