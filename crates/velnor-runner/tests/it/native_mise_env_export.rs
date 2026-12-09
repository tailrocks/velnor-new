// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::mise_double::each_row;
use crate::mise_world::{World, assert_failed, job_fixture};

#[test]
fn mise_action_refuses_to_export_a_name_that_could_split_the_env_file() -> Result<()> {
    let rows = [
        ("A B", "A B"),
        ("A=B", "A=B"),
        ("A<<B", "A<<B"),
        (r"A\nB", r"A\nB"),
        (r"A\rB", r"A\rB"),
        (r"A\u0000B", r"A\0B"),
        (r"A\u001bB", r"A\u{1b}B"),
        ("A-B", "A-B"),
        ("1A", "1A"),
    ];
    each_row(&rows, |(name, shown)| {
        let world = World::new()?;
        world.install_mise()?;
        world.configure_double(&[("EXTRA_ENV_NAME", name)])?;
        world.init_workspace(true)?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            &format!("mise env name '{shown}' cannot be exported to a later step"),
        );
        Ok(())
    })
}

#[test]
fn mise_action_exports_an_ordinary_extra_name() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.configure_double(&[("EXTRA_ENV_NAME", "EXTRA_OK")])?;
    world.init_workspace(true)?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    Ok(())
}
