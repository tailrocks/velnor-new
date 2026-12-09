// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::Result;

use crate::mise_double::each_row;
use crate::mise_world::{World, job_fixture};

#[test]
fn mise_action_drops_a_name_that_could_split_the_env_file() -> Result<()> {
    let names = [
        "A B",
        "A=B",
        "A<<B",
        r"A\nB",
        r"A\rB",
        r"A\u0000B",
        r"A\u001bB",
        "A-B",
        "1A",
    ];
    each_row(&names, |name| {
        let world = World::new()?;
        world.install_mise()?;
        world.configure_double(&[("EXTRA_ENV_NAME", name)])?;
        world.init_workspace(true)?;
        let script = "echo \"names=$(env | grep -c '^B=')\"";
        let job = world.with_final_script(&job_fixture("mise_action_ok"), script)?;
        let ran = world.run(&job, &[])?;
        assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
        assert!(ran.has_line("names=0"), "{}", ran.stdout);
        Ok(())
    })
}

const DROPPED: [&str; 13] = [
    "EXTRA_OK",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_KEY_0",
    "GIT_SSH_COMMAND",
    "HOST_CC",
    "PKG_CONFIG",
    "CMAKE_C_COMPILER",
    "GITHUB_ENV",
    "GITHUB_PATH",
    "RUNNER_TEMP",
    "GOTOOLCHAIN",
    "NODE_OPTIONS",
    "cflags",
];

fn later_step(settings: &[(&str, &str)], script: &str) -> Result<crate::exec_support::Ran> {
    let world = World::new()?;
    world.install_mise()?;
    world.configure_double(settings)?;
    world.init_workspace(true)?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), script)?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    Ok(ran)
}

#[test]
fn mise_action_drops_every_computed_name_that_is_not_allowlisted() -> Result<()> {
    each_row(&DROPPED, |name| {
        let script = format!("echo \"seen=[${{{name}}}]\"");
        let ran = later_step(&[("EXTRA_ENV_NAME", name)], &script)?;
        assert!(!ran.has_line("seen=[x]"), "{name}\n{}", ran.stdout);
        Ok(())
    })
}

#[test]
fn mise_action_forwards_rustup_home_only_when_it_is_the_stores() -> Result<()> {
    let script = "echo \"rustup_home=${RUSTUP_HOME-unset}\"";
    let store = later_step(
        &[
            ("EXTRA_ENV_NAME", "RUSTUP_HOME"),
            ("EXTRA_ENV_FROM", "MISE_RUSTUP_HOME"),
        ],
        script,
    )?;
    let line = store
        .lines()
        .into_iter()
        .find(|line| line.starts_with("rustup_home="))
        .map(str::to_owned);
    let line = line.as_deref().unwrap_or_default();
    assert!(
        line.ends_with("/rustup") && line != "rustup_home=unset",
        "{}",
        store.stdout
    );
    for other in ["/elsewhere/rustup", "/tmp/planted", "rustup"] {
        let ran = later_step(
            &[
                ("EXTRA_ENV_NAME", "RUSTUP_HOME"),
                ("EXTRA_ENV_VALUE", other),
            ],
            script,
        )?;
        assert!(ran.has_line("rustup_home=unset"), "{other}\n{}", ran.stdout);
    }
    Ok(())
}

#[test]
fn mise_action_forwards_rustup_toolchain_only_as_a_bare_name() -> Result<()> {
    let script = "echo \"toolchain=${RUSTUP_TOOLCHAIN-unset}\"";
    let rows = [
        ("1.90.0", true),
        ("stable", true),
        ("nightly-2026-01-01", true),
        ("stable-x86_64-unknown-linux-gnu", true),
        ("/opt/toolchain", false),
        ("/tmp/x/rust", false),
        ("../evil", false),
        ("a/b", false),
        ("..", false),
        (".hidden", false),
        ("a b", false),
    ];
    each_row(&rows, |(value, forwarded)| {
        let ran = later_step(
            &[
                ("EXTRA_ENV_NAME", "RUSTUP_TOOLCHAIN"),
                ("EXTRA_ENV_VALUE", value),
            ],
            script,
        )?;
        let expected = if forwarded {
            format!("toolchain={value}")
        } else {
            "toolchain=unset".to_owned()
        };
        assert!(ran.has_line(&expected), "{value}\n{}", ran.stdout);
        Ok(())
    })
}

#[test]
fn mise_action_treats_only_the_exact_name_path_as_the_search_path() -> Result<()> {
    let script = "echo \"$PATH\" | tr ':' '\\n' | sed 's/^/pathentry=/'";
    let ran = later_step(&[("EXTRA_ENV_NAME", "Path"), ("NO_PATHS", "1")], script)?;
    assert!(!ran.has_line("pathentry=x"), "{}", ran.stdout);
    Ok(())
}
