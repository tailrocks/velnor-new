// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;
use std::path::Path;

use anyhow::Result;

use crate::mise_double::prepared;
use crate::mise_job_home::tree;
use crate::mise_world::{assert_failed, job_fixture};

const NAME: &str = "velnor-mise-planted";

fn refused_at(plant: impl FnOnce(&Path, &Path) -> Result<()>) -> Result<()> {
    let world = prepared()?;
    let temp = world.canonical_temp()?;
    let outside = world.root.join("outside");
    std::fs::create_dir_all(&outside)?;
    std::fs::write(outside.join("sentinel"), "keep")?;
    plant(&temp.join(NAME), &outside)?;
    let before = (tree(&temp.join(NAME))?, tree(&outside)?);
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let ran = world.run(&job, &[("VELNOR_TEST_ISOLATION_NAME", NAME)])?;
    let refusal = format!(
        "create {}: File exists (os error 17)",
        temp.join(NAME).display()
    );
    assert_failed(&ran, &refusal);
    assert_eq!(before, (tree(&temp.join(NAME))?, tree(&outside)?));
    Ok(())
}

#[test]
fn mise_step_refuses_a_directory_planted_at_the_isolation_path() -> Result<()> {
    refused_at(|at, _| {
        std::fs::create_dir(at)?;
        std::fs::write(at.join("sentinel"), "keep")?;
        Ok(())
    })
}

#[test]
fn mise_step_refuses_a_link_planted_at_the_isolation_path() -> Result<()> {
    refused_at(|at, outside| Ok(symlink(outside, at)?))
}
