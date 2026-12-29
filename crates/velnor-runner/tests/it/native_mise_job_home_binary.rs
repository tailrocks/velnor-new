// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::exec_support::Ran;
use crate::mise_job_home::{
    BASE_URL, DIGEST, double_bytes, double_digest, link_refusal, tree, unfilled,
};
use crate::mise_server::{Reply, Server};
use crate::mise_world::{World, assert_failed, job_fixture};

const HOME_REFUSAL: &str = "mise policy: HOME must be an absolute directory below the root; tools cannot be installed into this job";

fn double_server() -> Result<Server> {
    Server::serve(Reply::Body(double_bytes()?))
}

fn run_with(world: &World, server: &Server, extra: &[(&str, &str)]) -> Result<Ran> {
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let digest = double_digest()?;
    let base = server.base();
    let mut env = vec![(BASE_URL, base.as_str()), (DIGEST, digest.as_str())];
    env.extend_from_slice(extra);
    world.run(&job, &env)
}

fn recording_binary(path: &Path, marker: &Path) -> Result<()> {
    std::fs::create_dir_all(path.parent().context("a binary has a parent")?)?;
    std::fs::write(path, format!("#!/bin/sh\ntouch '{}'\n", marker.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn home_link(world: &World) -> Result<std::path::PathBuf> {
    let outside = world.outside()?;
    std::fs::remove_dir_all(world.home())?;
    symlink(&outside, world.home())?;
    Ok(outside)
}

#[test]
fn mise_action_refuses_a_home_that_is_a_link_with_or_without_a_trailing_slash() -> Result<()> {
    for slash in ["", "/"] {
        let world = unfilled()?;
        let outside = home_link(&world)?;
        let before = tree(&outside)?;
        let given = format!("{}{slash}", world.home().display());
        let server = double_server()?;
        let ran = run_with(&world, &server, &[("HOME", &given)])?;
        assert_failed(&ran, &link_refusal(&world.home()));
        ensure!(
            tree(&outside)? == before,
            "the step wrote through HOME{slash}"
        );
        ensure!(server.requests().is_empty(), "{:?}", server.requests());
    }
    Ok(())
}

#[test]
fn mise_action_refuses_a_home_that_climbs_with_dotdot() -> Result<()> {
    let world = unfilled()?;
    let given = format!("{}/../home", world.home().display());
    let server = double_server()?;
    let ran = run_with(&world, &server, &[("HOME", &given)])?;
    assert_failed(&ran, HOME_REFUSAL);
    ensure!(server.requests().is_empty(), "{:?}", server.requests());
    Ok(())
}

#[test]
fn mise_action_installs_into_a_home_whose_ancestor_is_a_link_with_links_in_either_spelling()
-> Result<()> {
    let world = unfilled()?;
    world.arm_probe()?;
    let alias = world.root.join("alias");
    symlink(&world.root, &alias)?;
    let given = alias.join("home");
    let real = std::fs::canonicalize(world.home())?;
    std::fs::create_dir_all(world.home().join(".cargo/bin"))?;
    std::fs::create_dir_all(world.installs().join("node"))?;
    symlink(real.join(".cargo/bin"), world.installs().join("rust"))?;
    symlink(
        given.join(".local/share/mise/installs/rust"),
        world.installs().join("node/latest"),
    )?;
    let server = double_server()?;
    let given_text = given.display().to_string();
    let ran = run_with(&world, &server, &[("HOME", &given_text)])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        std::fs::symlink_metadata(world.installs().join("probe"))?.is_file(),
        "the probe is not in the real installs directory"
    );
    Ok(())
}

#[test]
fn mise_action_never_runs_an_executable_a_download_hook_puts_behind_the_version_directory()
-> Result<()> {
    let world = unfilled()?;
    let marker = world.root.join("ran-marker");
    let decoy = world.root.join("decoy");
    recording_binary(&decoy.join("mise"), &marker)?;
    let proof = world.root.join("hook-planted");
    let (version, moved) = (world.job_binary_dir(), world.root.join("moved"));
    let (planted, target) = (proof.clone(), decoy.clone());
    let server = Server::serve(Reply::Hooked {
        before: Box::new(move || {
            if std::fs::rename(&version, &moved).is_ok() && symlink(&target, &version).is_ok() {
                let _ = std::fs::write(&planted, "");
            }
        }),
        body: double_bytes()?,
    })?;
    let ran = run_with(&world, &server, &[])?;
    ensure!(
        proof.is_file(),
        "the download hook did not retarget: {}",
        ran.stdout
    );
    assert_failed(&ran, &link_refusal(&world.job_binary_dir()));
    ensure!(!marker.exists(), "the retargeted executable ran");
    Ok(())
}

fn refuses_a_binary_swapped_by(hook: &str, swap_when: &str) -> Result<()> {
    let world = unfilled()?;
    world.allow_mise_writes(world.root.clone());
    let marker = world.root.join("ran-marker");
    let decoy = world.root.join("decoy-mise");
    recording_binary(&decoy, &marker)?;
    let binary = world.job_binary();
    let counter = world.root.join(format!("{hook}-calls"));
    let swap = format!(
        "n=$(( $(cat '{counter}' 2>/dev/null || echo 0) + 1 ))\necho \"$n\" > '{counter}'\nif [ \"$n\" = {swap_when} ]; then cp '{decoy}' '{binary}.new'; mv '{binary}.new' '{binary}'; fi",
        counter = counter.display(),
        decoy = decoy.display(),
        binary = binary.display(),
    );
    world.arm_hooks(&[(hook, &swap)])?;
    let ran = run_with(&world, &double_server()?, &[])?;
    ensure!(
        std::fs::read(&binary)? == std::fs::read(&decoy)?,
        "the {hook} hook did not replace the binary: {}",
        ran.stdout
    );
    assert_failed(
        &ran,
        &format!(
            "mise policy: {} is not the verified mise binary",
            binary.display()
        ),
    );
    ensure!(!marker.exists(), "the replaced binary ran");
    Ok(())
}

#[test]
fn mise_action_never_runs_a_binary_replaced_between_mise_calls() -> Result<()> {
    refuses_a_binary_swapped_by("config", "1")
}

#[test]
fn mise_action_fails_when_the_binary_is_replaced_before_the_path_export() -> Result<()> {
    refuses_a_binary_swapped_by("env", "2")
}

#[cfg(target_os = "linux")]
#[test]
fn mise_action_runs_the_verified_inode_after_its_path_is_swapped_to_a_decoy() -> Result<()> {
    let world = unfilled()?;
    world.allow_mise_writes(world.root.clone());
    world.configure_job_double(&[])?;
    let marker = world.root.join("decoy-ran");
    let decoy = world.root.join("decoy-mise");
    recording_binary(&decoy, &marker)?;
    let server = double_server()?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let digest = double_digest()?;
    let base = server.base();
    let decoy_text = decoy.display().to_string();
    let ran = world.run(
        &job,
        &[
            (BASE_URL, base.as_str()),
            (DIGEST, digest.as_str()),
            ("VELNOR_TEST_MISE_SWAP_BINARY_TO", decoy_text.as_str()),
        ],
    )?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(!marker.exists(), "the decoy ran\n{}", ran.stdout);
    ensure!(
        std::fs::read(world.job_binary())? == double_bytes()?,
        "the verified binary was not restored"
    );
    ensure!(!world.mise_calls().is_empty(), "mise did not run");
    Ok(())
}
