// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use anyhow::{Result, ensure};

use crate::mise_job_home::{double_bytes, tree, unfilled};
use crate::mise_server::{Reply, Server};
use crate::mise_world::{World, job_fixture};

fn swap_temp(outside: &Path) -> String {
    format!(
        "mv \"$RUNNER_TEMP\" \"$RUNNER_TEMP.moved\"\nln -s '{}' \"$RUNNER_TEMP\"",
        outside.display()
    )
}

fn assert_outside_empty(outside: &Path, stdout: &str) -> Result<()> {
    ensure!(
        tree(outside)?.len() == 1,
        "the outside directory changed: {:?}\n{stdout}",
        tree(outside)?
    );
    Ok(())
}

#[test]
fn mise_action_job_source_ignores_a_replaced_runner_temp() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let outside = world.outside()?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let job = world.with_leading_script(&job, &swap_temp(&outside))?;
    let server = Server::serve(Reply::Body(double_bytes()?))?;
    let ran = world.run_downloading(&job, &server)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_outside_empty(&outside, &ran.stdout)
}

#[test]
fn mise_action_host_source_ignores_a_replaced_runner_temp() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let outside = world.outside()?;
    let job = world.with_leading_script(&job_fixture("mise_action_ok"), &swap_temp(&outside))?;
    let ran = world.run(&job, &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_outside_empty(&outside, &ran.stdout)
}
