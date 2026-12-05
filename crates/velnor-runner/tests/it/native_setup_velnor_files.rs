// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::exec_support::Ran;
use crate::mise_world::{SHA_PLACEHOLDER, World, job_fixture, real_action};

fn run_probe(embedded: &str, trailing: &[Value]) -> Result<Ran> {
    let world = World::new()?;
    let real = real_action()?;
    let (header, _) = real
        .split_once("  steps:")
        .context("the action has steps")?;
    let action =
        format!("{header}  steps:\n    - name: Probe\n      shell: bash\n      run: |\n{embedded}");
    let sha = world.publish_action(&action)?;
    let job = world.with_text(
        &job_fixture("setup_velnor_real_action"),
        &[(SHA_PLACEHOLDER, &sha)],
    )?;
    let job = world.with_trailing_scripts(&job, trailing)?;
    world.run(&job, &[])
}

#[test]
fn setup_velnor_embedded_step_output_does_not_reach_the_caller() -> Result<()> {
    let ran = run_probe(
        "        echo name=value >> \"$GITHUB_OUTPUT\"\n        echo X=1 >> \"$GITHUB_ENV\"\n        echo /probe/bin >> \"$GITHUB_PATH\"\n",
        &[
            json!({"type": 3, "expr": "format('echo got=[{0}]', steps.velnor.outputs.name)"}),
            json!({"type": 0, "lit": "echo env=[$X]"}),
            json!({"type": 0, "lit": "echo path=[$PATH]"}),
        ],
    )?;
    ensure!(
        ran.has_line("got=[]")
            && ran.has_line("env=[1]")
            && ran
                .stdout
                .lines()
                .any(|l| l.starts_with("path=[/probe/bin:"))
            && ran.has_line("job succeeded"),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn setup_velnor_embedded_step_state_is_discarded() -> Result<()> {
    let ran = run_probe(
        "        echo k=v >> \"$GITHUB_STATE\"\n",
        &[json!({"type": 0, "lit": "echo state=[$STATE_k]"})],
    )?;
    ensure!(
        ran.has_line("state=[]") && ran.has_line("job succeeded"),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn setup_velnor_embedded_step_malformed_output_line_fails_the_step() -> Result<()> {
    let ran = run_probe(
        "        echo not-a-pair >> \"$GITHUB_OUTPUT\"\n",
        &[json!({"type": 0, "lit": "echo after-probe"})],
    )?;
    ensure!(
        !ran.has_line("job succeeded") && !ran.has_line("after-probe"),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn setup_velnor_embedded_step_malformed_state_line_fails_the_step() -> Result<()> {
    let ran = run_probe(
        "        echo not-a-pair >> \"$GITHUB_STATE\"\n",
        &[json!({"type": 0, "lit": "echo after-probe"})],
    )?;
    ensure!(
        !ran.has_line("job succeeded") && !ran.has_line("after-probe"),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn setup_velnor_renders_github_action_status_as_success() -> Result<()> {
    let world = World::new()?;
    let real = real_action()?;
    let (header, _) = real
        .split_once("  steps:")
        .context("the action has steps")?;
    let action = format!(
        "{header}  steps:\n    - name: s-${{{{ github.action_status }}}}\n      shell: bash\n      run: echo status=[${{{{ github.action_status }}}}]\n"
    );
    let sha = world.publish_action(&action)?;
    let job = world.with_text(
        &job_fixture("setup_velnor_real_action"),
        &[(SHA_PLACEHOLDER, &sha)],
    )?;
    let ran = world.run(&job, &[])?;
    ensure!(
        ran.has_line("setup-velnor step: s-success")
            && ran.has_line("status=[success]")
            && ran.has_line("job succeeded"),
        "{}",
        ran.stdout
    );
    Ok(())
}
