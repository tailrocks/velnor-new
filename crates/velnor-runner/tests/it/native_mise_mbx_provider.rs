// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};

use crate::mise_job_home::double_bytes;
use crate::mise_mbx::{PINNED_MBX, plant_executable, routed_config, routed_lock};
use crate::mise_real::real_mise;
use crate::mise_server::{Reply, Server};
use crate::mise_store::StoreMode;
use crate::mise_world::{World, assert_failed, job_fixture};
use crate::native_mise_readonly::repository_world;

const MISSING: &str = "mise policy: tool 'mr-boxington' is not installed in the tools store";

#[test]
fn mise_action_installs_the_mbx_provider_into_the_job_when_routing_is_declared() -> Result<()> {
    let mut world = World::new()?;
    world.store_mode = StoreMode::Unfilled;
    world.init_workspace_with_lock(&routed_config(), &routed_lock())?;
    std::fs::create_dir_all(world.home()).context("create HOME")?;
    world.configure_job_double(&[])?;
    let root = world
        .home()
        .join(".local/share/mise/installs/mr-boxington/1.31.0");
    plant_executable(&root.join("mbx"), PINNED_MBX)?;
    std::fs::create_dir_all(root.join(".mise-bins")).context("create the mise bins")?;
    std::os::unix::fs::symlink(root.join("mbx"), root.join(".mise-bins/mbx"))
        .context("link the mise bin")?;
    let server = Server::serve(Reply::Body(double_bytes()?))?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let job = world.with_input(&job, "install_args", "rust")?;
    let ran = world.run_downloading(&job, &server)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        world.mise_installs() == vec!["argv=install --locked rust mr-boxington"],
        "{:?}",
        world.mise_calls()
    );
    let shim = world.temp().join("command-wrappers/bin/cargo");
    ensure!(shim.is_file(), "no cargo shim at {}", shim.display());
    Ok(())
}

#[test]
fn mise_action_refuses_routing_when_the_sealed_store_has_no_mbx_provider() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace_with_lock(&routed_config(), &routed_lock())?;
    world.install_store_homes()?;
    world.seal_read_only()?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert_failed(
        &ran,
        &format!("{MISSING} ({})", world.pinned_mbx_root().display()),
    );
    ensure!(
        !world.temp().join("command-wrappers").exists(),
        "a cargo shim was written"
    );
    Ok(())
}

#[test]
fn mise_action_refuses_routing_when_real_mise_has_no_mbx_in_the_sealed_store() -> Result<()> {
    let real = real_mise(&World::new()?)?;
    let world = repository_world(&real)?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), "true")?;
    world.seal_read_only()?;
    let ran = World::finish(world.start_clean(&job, &[])?)?;
    ensure!(
        ran.stdout.contains(MISSING),
        "({}) {}",
        real.version,
        ran.stdout
    );
    ensure!(ran.has_line("job failed"), "{}", ran.stdout);
    ensure!(
        !world.temp().join("command-wrappers").exists(),
        "a cargo shim was written"
    );
    Ok(())
}

#[test]
fn mise_action_does_not_route_an_empty_wrappers_table() -> Result<()> {
    let mut world = World::new()?;
    world.store_mode = StoreMode::Unfilled;
    let config = "wrappers = {}\n\n[settings]\nlockfile = true\n\n[tools]\nrust = \"1.90.0\"\n";
    let lock = "[[tools.rust]]\nversion = \"1.90.0\"\nbackend = \"core:rust\"\n";
    world.init_workspace_with_lock(config, lock)?;
    std::fs::create_dir_all(world.home()).context("create HOME")?;
    world.configure_job_double(&[])?;
    let server = Server::serve(Reply::Body(double_bytes()?))?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let job = world.with_input(&job, "install_args", "rust")?;
    let ran = world.run_downloading(&job, &server)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        world.mise_installs() == vec!["argv=install --locked rust"],
        "{:?}",
        world.mise_calls()
    );
    ensure!(
        !world.temp().join("command-wrappers").exists(),
        "a cargo shim was written"
    );
    let calls = world.calls();
    let received = String::from_utf8(calls[0].files["mise.toml"].clone())?;
    ensure!(
        received.parse::<toml::Table>()?.get("wrappers")
            == Some(&toml::Value::Table(toml::Table::new())),
        "mise did not receive the wrappers table untouched: {received}"
    );
    Ok(())
}
