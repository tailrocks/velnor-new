// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::mise_double::prepared;
use crate::mise_job_home::tree;
use crate::mise_world::{assert_failed, job_fixture};

const NAME: &str = "velnor-mise-planted";

fn refused_at(kind: &str) -> Result<()> {
    let world = prepared()?;
    let outside = world.root.join("outside");
    std::fs::create_dir_all(&outside)?;
    std::fs::write(outside.join("sentinel"), "keep")?;
    let before = tree(&outside)?;
    let plant = if kind == "dir" {
        "dir".to_owned()
    } else {
        format!("link:{}", outside.display())
    };
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let ran = world.run(
        &job,
        &[
            ("VELNOR_TEST_ISOLATION_NAME", NAME),
            ("VELNOR_TEST_ISOLATION_PLANT", &plant),
        ],
    )?;
    assert!(!ran.has_line("job succeeded"), "{}", ran.stdout);
    assert!(
        ran.stdout.lines().any(|line| {
            line.starts_with("create ")
                && line.ends_with(&format!("{NAME}: File exists (os error 17)"))
        }),
        "{}",
        ran.stdout
    );
    assert_failed(&ran, "step 1 failed");
    assert_eq!(before, tree(&outside)?);
    Ok(())
}

#[test]
fn mise_step_refuses_a_directory_planted_at_the_isolation_path() -> Result<()> {
    refused_at("dir")
}

#[test]
fn mise_step_refuses_a_link_planted_at_the_isolation_path() -> Result<()> {
    refused_at("link")
}
