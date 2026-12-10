// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::declared_fixture::{TestResult, refusal, workflow};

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
        assert!(text.contains(id) && text.contains("reserved"), "{id}: {text}");
    }
    Ok(())
}

#[test]
fn a_declared_step_cannot_read_the_output_of_a_generated_token_step() -> TestResult {
    for id in ["private-token", "release-assets-token"] {
        let text = refusal(&config(&format!(
            "\n[[workflow.job.step]]\nname = \"Read\"\nrun = \"echo ok\"\nenv = {{ TOKEN = \"${{{{ steps.{id}.outputs.token }}}}\" }}\n"
        )))?;
        assert!(text.contains(id), "{id}: {text}");
    }
    Ok(())
}
