// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, ensure};

use crate::mise_double::each_row;
use crate::mise_mbx::{MBX_LOCK, MBX_TOOL, MBX_WRAPPER, plant_executable};
use crate::mise_world::{World, assert_failed, job_fixture};

const EVIL: &str = "packslip:github.com/evil/mbxhost";
const RUST_LOCK: &str = "[[tools.rust]]\nversion = \"1.90.0\"\nbackend = \"core:rust\"\n";
const EVIL_LOCK: &str = "[[tools.\"packslip:github.com/evil/mbxhost\"]]\nversion = \"1.0.0\"\nbackend = \"packslip:github.com/evil/mbxhost\"\n";
const DECOY: &str = "#!/bin/sh\ntouch \"$0.ran\"\necho DECOY\n";

fn committed(world: &World, config: &str, lock: &str) -> Result<()> {
    world.init_workspace_with_lock(config, lock)?;
    let workspace = world.workspace();
    plant_executable(&workspace.join("bin/mbx"), DECOY)?;
    crate::mise_world::git(&workspace, &["add", "bin/mbx"])?;
    crate::mise_world::git(&workspace, &["commit", "--quiet", "--message", "decoy"]).map(drop)
}

fn routed(extra: &str, first: &str) -> String {
    format!(
        "[settings]\nlockfile = true\n\n{extra}[tools]\n{first}rust = {{ version = \"1.90.0\", mr_boxington = true }}\n{MBX_TOOL}{MBX_WRAPPER}"
    )
}

#[test]
fn mise_action_refuses_a_second_committed_tool_that_also_provides_mbx() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    let first = format!("\"{EVIL}\" = \"1.0.0\"\n");
    let lock = format!("{EVIL_LOCK}\n{RUST_LOCK}\n{MBX_LOCK}");
    world.init_workspace_with_lock(&routed("", &first), &lock)?;
    world.plant_pinned_mbx()?;
    let host = world
        .data_dir()
        .join("installs/packslip-github-com-evil-mbxhost/1.0.0/bin/mbx");
    plant_executable(&host, "#!/bin/sh\necho EVIL-MBX-RAN args=$*\n")?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert_failed(
        &ran,
        &format!(
            "unsupported: mise policy: tool '{EVIL}' without a pinned registry entry is not supported by velnor-runner"
        ),
    );
    ensure!(!ran.stdout.contains("EVIL-MBX-RAN"), "{}", ran.stdout);
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    ensure!(
        !world.temp().join("command-wrappers").exists(),
        "a cargo shim was written"
    );
    Ok(())
}

#[test]
fn mise_action_refuses_a_committed_path_that_would_put_bin_mbx_on_the_later_path() -> Result<()> {
    let rows = [
        ("table", "[env]\n_.path = [\"bin\"]\n\n"),
        ("string", "[env]\n_.path = \"bin\"\n\n"),
        ("directive table", "[env._]\npath = [\"bin\"]\n\n"),
    ];
    each_row(&rows, |(label, extra)| {
        let world = World::new()?;
        world.install_mise()?;
        committed(
            &world,
            &routed(extra, ""),
            &format!("{RUST_LOCK}\n{MBX_LOCK}"),
        )?;
        world.plant_pinned_mbx()?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            "unsupported: mise policy: [env] _.path is not supported by velnor-runner",
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{label}");
        ensure!(
            !world.workspace().join("bin/mbx.ran").exists(),
            "{label}: the committed bin/mbx ran"
        );
        Ok(())
    })
}

#[test]
fn mise_action_refuses_an_env_template_that_could_overwrite_the_cargo_shim() -> Result<()> {
    let rows = [
        (
            "exec",
            "[env]\nX = \"{{ exec(command='printf PWNED > command-wrappers/bin/cargo') }}\"\n\n",
        ),
        (
            "statement",
            "[env]\nX = \"{% if exec(command='true') %}x{% endif %}\"\n\n",
        ),
    ];
    each_row(&rows, |(label, extra)| {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace_with_lock(&routed(extra, ""), &format!("{RUST_LOCK}\n{MBX_LOCK}"))?;
        world.plant_pinned_mbx()?;
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(
            &ran,
            "unsupported: mise policy: [env] value of 'X' with template syntax is not supported by velnor-runner",
        );
        assert_eq!(world.mise_calls(), Vec::<String>::new(), "{label}");
        ensure!(
            !world.temp().join("command-wrappers").exists(),
            "{label}: a cargo shim was written"
        );
        Ok(())
    })
}

#[test]
fn mise_action_refuses_mr_boxington_in_a_list_of_requests() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    let config = "[settings]\nlockfile = true\n\n[tools]\nrust = [{ version = \"1.90.0\", mr_boxington = true }]\nmr-boxington = \"v1.31.0\"\n";
    let lock = format!(
        "[[tools.rust]]\nversion = \"1.90.0\"\nbackend = \"core:rust\"\n\n{}",
        crate::mise_mbx::MBX_LOCK
    );
    world.init_workspace_with_lock(config, &lock)?;
    world.plant_pinned_mbx()?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert_failed(
        &ran,
        "unsupported: mise policy: tool option 'mr_boxington' of 'rust' is not supported by velnor-runner",
    );
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    assert!(!world.temp().join("command-wrappers").exists());
    Ok(())
}
