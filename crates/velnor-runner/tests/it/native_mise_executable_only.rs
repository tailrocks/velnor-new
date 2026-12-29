// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;

use anyhow::Result;

use crate::mise_job_home::{double_bytes, unfilled};
use crate::mise_server::{Reply, Server};
use crate::mise_store::{Dir, StoreMode};
use crate::mise_world::{CONFIG, World, assert_failed, job_fixture};

#[test]
fn mise_action_installs_only_the_executable_when_every_switch_is_off() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let mut job = job_fixture("mise_action_ok");
    for name in ["install", "env", "export_path", "add_shims_to_path"] {
        job = world.with_input(&job, name, "false")?;
    }
    job = world.with_input(&job, "working_directory", &world.temp().to_string_lossy())?;
    let job = world.with_final_script(
        &job,
        "echo \"search=$PATH\"; echo \"data=${MISE_DATA_DIR:-unset} auto=${MISE_AUTO_INSTALL:-unset}\"",
    )?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    let data = format!("data={} auto=false", world.data_dir().display());
    assert!(ran.has_line(&data), "{data}\n{}", ran.stdout);
    let search = ran
        .stdout
        .lines()
        .find(|line| line.starts_with("search="))
        .unwrap_or_default();
    assert!(
        search.contains(&world.binary_dir().to_string_lossy().into_owned()),
        "{search}"
    );
    Ok(())
}

#[test]
fn mise_action_refuses_a_working_directory_other_than_the_runner_temp() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let mut job = job_fixture("mise_action_ok");
    for name in ["install", "env", "export_path", "add_shims_to_path"] {
        job = world.with_input(&job, name, "false")?;
    }
    let job = world.with_input(&job, "working_directory", "sub")?;
    let ran = world.run(&job, &[])?;
    assert!(!ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn mise_action_takes_the_runner_temp_directory_as_an_expression() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let mut job = job_fixture("mise_action_ok");
    for name in ["install", "env", "export_path", "add_shims_to_path"] {
        job = world.with_input(&job, name, "false")?;
    }
    let job = world.with_input(&job, "working_directory", "${{ runner.temp }}")?;
    let job = world.only_first_step(&job)?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn mise_action_executable_only_mode_keeps_the_store_rust_homes_and_exports_no_shims_dir()
-> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let mut job = job_fixture("mise_action_ok");
    for name in ["install", "env", "export_path", "add_shims_to_path"] {
        job = world.with_input(&job, name, "false")?;
    }
    job = world.with_input(&job, "working_directory", &world.temp().to_string_lossy())?;
    let job = world.with_final_script(
        &job,
        "echo \"cargo=$MISE_CARGO_HOME\"; echo \"rustup=$MISE_RUSTUP_HOME\"; echo \"shims=${MISE_SHIMS_DIR-}\"",
    )?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    for want in [
        format!("cargo={}", world.cargo_dir().display()),
        format!("rustup={}", world.rustup_dir().display()),
        "shims=".to_owned(),
    ] {
        assert!(ran.has_line(&want), "{want}\n{}", ran.stdout);
    }
    Ok(())
}

#[test]
fn mise_action_executable_only_mode_refuses_a_store_that_is_not_read_only() -> Result<()> {
    let mut world = World::new()?;
    world.store_mode = StoreMode::Writable(Dir::Binary);
    world.install_mise()?;
    world.init_workspace(true)?;
    let mut job = job_fixture("mise_action_ok");
    for name in ["install", "env", "export_path", "add_shims_to_path"] {
        job = world.with_input(&job, name, "false")?;
    }
    job = world.with_input(&job, "working_directory", &world.temp().to_string_lossy())?;
    let ran = world.run(&job, &[])?;
    assert_failed(
        &ran,
        &format!(
            "mise policy: {} {} is not on a read-only mount; the tools store must be mounted read-only",
            Dir::Binary.role(),
            world.dir(Dir::Binary).display()
        ),
    );
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    Ok(())
}

#[test]
fn mise_action_executable_only_mode_ignores_config_keys_the_install_policy_refuses() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace_with(
        &format!("{CONFIG}\n[wrappers.cargo]\nrun = \"cargo\"\n"),
        true,
    )?;
    let mut job = job_fixture("mise_action_ok");
    for name in ["install", "env", "export_path", "add_shims_to_path"] {
        job = world.with_input(&job, name, "false")?;
    }
    job = world.with_input(&job, "working_directory", &world.temp().to_string_lossy())?;
    let job = world.only_first_step(&job)?;
    let ran = world.run(&job, &[])?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    Ok(())
}

fn executable_only_job(world: &World) -> Result<std::path::PathBuf> {
    let mut job = job_fixture("mise_action_ok");
    for name in ["install", "env", "export_path", "add_shims_to_path"] {
        job = world.with_input(&job, name, "false")?;
    }
    world.with_input(&job, "working_directory", &world.temp().to_string_lossy())
}

#[test]
fn mise_action_executable_only_job_source_exports_the_downloaded_binary() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let job = executable_only_job(&world)?;
    let job = world.with_final_script(
        &job,
        "echo \"mise=$(command -v mise)\"; echo \"data=${MISE_DATA_DIR:-unset}\"",
    )?;
    let server = Server::serve(Reply::Body(double_bytes()?))?;
    let ran = world.run_downloading(&job, &server)?;
    assert!(ran.has_line("job succeeded"), "{}", ran.stdout);
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    let expected_mise = format!("mise={}", world.job_binary().display());
    assert!(
        ran.has_line(&expected_mise),
        "{expected_mise}\n{}",
        ran.stdout
    );
    let expected_data = format!("data={}", world.home().join(".local/share/mise").display());
    assert!(
        ran.has_line(&expected_data),
        "{expected_data}\n{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn mise_action_executable_only_refuses_an_executable_next_to_the_job_binary() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let marker = world.root.join("planted-ran");
    let planted = world.job_binary_dir().join("git");
    std::fs::write(
        &planted,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )?;
    std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(0o755))?;
    let job = executable_only_job(&world)?;
    let job = world.with_final_script(&job, "git")?;
    let server = Server::serve(Reply::Body(double_bytes()?))?;
    let ran = world.run_downloading(&job, &server)?;
    let expected = format!(
        "mise policy: {} holds git next to the verified mise binary; refusing to run mise with it on the PATH",
        world.job_binary_dir().display()
    );
    assert_failed(&ran, &expected);
    assert!(!marker.exists(), "the planted git ran");
    assert_eq!(world.mise_calls(), Vec::<String>::new());
    Ok(())
}
