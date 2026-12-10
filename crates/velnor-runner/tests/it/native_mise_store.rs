// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result};

use crate::mise_double::{each_row, prepared, private_dirs};
use crate::mise_world::{assert_failed, job_fixture};

type Pairs<'a> = Vec<(&'a str, &'a str)>;

#[test]
fn mise_action_takes_cargo_and_rustup_homes_only_from_the_store() -> Result<()> {
    each_row(&["job message", "process env", "neither"], |row| {
        let world = prepared()?;
        let (job_env, process_env): (Pairs<'_>, Pairs<'_>) = match row {
            "job message" => (
                vec![("CARGO_HOME", "/c"), ("RUSTUP_HOME", "/r"), ("HOME", "/h")],
                vec![],
            ),
            "process env" => (vec![], vec![("CARGO_HOME", "/pc"), ("RUSTUP_HOME", "/pr")]),
            _ => (vec![], vec![]),
        };
        let job = world.with_job_env(&job_fixture("mise_action_ok"), &job_env)?;
        let ran = world.run(&job, &process_env)?;
        assert!(ran.has_line("job succeeded"), "{row}\n{}", ran.stdout);
        let tools = world.tools_dir();
        let calls = world.calls();
        assert_eq!(calls.len(), 4, "{row}");
        for call in calls {
            let label = format!("{row} {}", call.argv);
            assert_eq!(
                call.env_value("MISE_CARGO_HOME"),
                tools.join("cargo").display().to_string(),
                "{label}"
            );
            assert_eq!(
                call.env_value("MISE_RUSTUP_HOME"),
                tools.join("rustup").display().to_string(),
                "{label}"
            );
            for name in ["CARGO_HOME", "RUSTUP_HOME"] {
                assert!(!call.env.contains_key(name), "{label}: {name} leaked");
            }
        }
        Ok(())
    })
}

#[test]
fn mise_action_refuses_a_path_entry_inside_the_private_copy() -> Result<()> {
    let world = prepared()?;
    world.configure_double(&[("EMBEDDED", "1"), ("NO_PATHS", "1")])?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), "echo \"path=$PATH\"")?;
    let ran = world.run(&job, &[])?;
    let private = world
        .calls()
        .first()
        .context("the recorded calls")?
        .pwd
        .display()
        .to_string();
    assert_failed(
        &ran,
        &format!("mise policy: PATH entry {private}/bin is outside the read-only tools store"),
    );
    assert!(!ran.stdout.contains("path="), "{}", ran.stdout);
    assert_eq!(private_dirs(&world)?, Vec::<String>::new());
    Ok(())
}

#[test]
fn mise_action_refuses_a_path_entry_that_holds_a_colon() -> Result<()> {
    let world = prepared()?;
    let entry = format!(
        "{}/tool-bin:{}/tool-bin",
        world.binary_dir().display(),
        "/usr"
    );
    world.configure_double(&[("EXTRA_DIR", &entry)])?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), "echo \"path=$PATH\"")?;
    let ran = world.run(&job, &[])?;
    assert_failed(
        &ran,
        &format!("mise policy: PATH entry {entry} contains a path separator"),
    );
    assert!(!ran.stdout.contains("path="), "{}", ran.stdout);
    Ok(())
}
