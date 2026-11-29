// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};
use serde_json::json;

use crate::mise_world::{SHA_PLACEHOLDER, World, job_fixture, real_action};

#[test]
fn setup_velnor_embedded_step_output_does_not_reach_the_caller() -> Result<()> {
    let world = World::new()?;
    let real = real_action()?;
    let (header, _) = real
        .split_once("  steps:")
        .context("the action has steps")?;
    let action = format!(
        "{header}  steps:\n    - name: Probe\n      shell: bash\n      run: |\n        echo name=value >> \"$GITHUB_OUTPUT\"\n        echo X=1 >> \"$GITHUB_ENV\"\n"
    );
    let sha = world.publish_action(&action)?;
    let job = world.with_text(
        &job_fixture("setup_velnor_real_action"),
        &[(SHA_PLACEHOLDER, &sha)],
    )?;
    let job = world.with_trailing_scripts(
        &job,
        &[
            json!({"type": 3, "expr": "format('echo got=[{0}]', steps.velnor.outputs.name)"}),
            json!({"type": 0, "lit": "echo env=[$X]"}),
        ],
    )?;
    let ran = world.run(&job, &[])?;
    ensure!(
        ran.has_line("got=[]") && ran.has_line("env=[1]") && ran.has_line("job succeeded"),
        "{}",
        ran.stdout
    );
    Ok(())
}
