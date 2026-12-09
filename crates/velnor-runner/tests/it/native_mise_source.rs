// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, ensure};

use crate::mise_double::prepared;
use crate::mise_job_home::BASE_URL;
use crate::mise_server::{Reply, Server};
use crate::mise_world::{World, assert_failed, job_fixture};

const CARGO_HOME_SCRIPT: &str = "echo \"cargo_home=${CARGO_HOME-unset}\"";
const TOOLCHAIN: &[u8] = b"[toolchain]\nchannel = \"1.100.0\"\n";

fn ready_line(world: &World) -> String {
    format!(
        "velnor: tools {} ready (installed nothing)",
        world.tools_key()
    )
}

#[test]
fn mise_action_on_a_ready_store_runs_no_install_and_exports_no_cargo_home() -> Result<()> {
    let world = prepared()?;
    world.configure_double(&[("CARGO_HOME_FROM_ENV", "1")])?;
    let server = Server::serve(Reply::Body(Vec::new()))?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), CARGO_HOME_SCRIPT)?;
    let ran = world.run(&job, &[(BASE_URL, &server.base())])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(world.mise_installs().is_empty(), "{:?}", world.mise_calls());
    ensure!(server.requests().is_empty(), "{:?}", server.requests());
    ensure!(ran.has_line("cargo_home=unset"), "{}", ran.stdout);
    ensure!(ran.has_line(&ready_line(&world)), "{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_exports_a_cargo_home_that_differs_from_the_stores() -> Result<()> {
    let world = prepared()?;
    world.configure_double(&[("CARGO_HOME_OTHER", "/elsewhere/cargo")])?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), CARGO_HOME_SCRIPT)?;
    let ran = world.run(&job, &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        ran.has_line("cargo_home=/elsewhere/cargo"),
        "{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn mise_action_downloads_nothing_when_the_store_is_ready() -> Result<()> {
    let world = prepared()?;
    let server = Server::serve(Reply::Body(Vec::new()))?;
    let ran = world.run(
        &job_fixture("mise_action_ok"),
        &[(BASE_URL, &server.base())],
    )?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        server.requests().is_empty(),
        "requests: {:?}",
        server.requests()
    );
    Ok(())
}

#[test]
fn mise_action_keys_the_store_by_the_committed_rust_toolchain_file() -> Result<()> {
    let world = prepared()?;
    world.commit_rust_toolchain(TOOLCHAIN)?;
    std::fs::write(
        world.workspace().join("rust-toolchain.toml"),
        "[toolchain]\nchannel = \"1.101.0\"\n",
    )?;
    let server = Server::serve(Reply::Body(Vec::new()))?;
    let ran = world.run(
        &job_fixture("mise_action_ok"),
        &[(BASE_URL, &server.base())],
    )?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(ran.has_line(&ready_line(&world)), "{}", ran.stdout);
    ensure!(world.mise_installs().is_empty(), "{:?}", world.mise_calls());
    ensure!(server.requests().is_empty(), "{:?}", server.requests());
    Ok(())
}

#[test]
fn mise_action_refuses_a_committed_rust_toolchain_symlink() -> Result<()> {
    let world = prepared()?;
    world.commit_rust_toolchain_symlink()?;
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    assert_failed(
        &ran,
        "mise policy: rust-toolchain.toml is missing from the trusted commit or is not a regular file",
    );
    ensure!(world.mise_calls().is_empty(), "{:?}", world.mise_calls());
    Ok(())
}

#[test]
fn mise_action_counts_a_ready_file_with_any_content_as_ready() -> Result<()> {
    let world = prepared()?;
    world.unseal_store()?;
    std::fs::create_dir_all(world.tools_dir())?;
    std::fs::write(world.ready_file(), b"{ not json\0\xff arbitrary\n")?;
    let server = Server::serve(Reply::Body(Vec::new()))?;
    let ran = world.run(
        &job_fixture("mise_action_ok"),
        &[(BASE_URL, &server.base())],
    )?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(ran.has_line(&ready_line(&world)), "{}", ran.stdout);
    ensure!(world.mise_installs().is_empty(), "{:?}", world.mise_calls());
    ensure!(server.requests().is_empty(), "{:?}", server.requests());
    Ok(())
}
