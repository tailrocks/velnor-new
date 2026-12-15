// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::mise_job_home::{BASE_URL, DIGEST, double_bytes, double_digest, tree, unfilled};
use crate::mise_server::{Reply, Server};
use crate::mise_world::{World, assert_failed, job_fixture};

const MARKER: &str = "marker";
const ISOLATION: &str = "mise policy: isolation name must be one path component";

fn double_server() -> Result<Server> {
    Server::serve(Reply::Body(double_bytes()?))
}

fn installs_dir(world: &World) -> PathBuf {
    world.home().join(".local/share/mise/installs")
}

fn marker_file(world: &World) -> PathBuf {
    installs_dir(world).join(MARKER)
}

fn arm_install_marker(world: &World) -> Result<()> {
    let script = world.root.join("write-installs-marker.sh");
    std::fs::write(
        &script,
        "#!/bin/sh\nmkdir -p \"$MISE_DATA_DIR/installs\"\n: > \"$MISE_DATA_DIR/installs/marker\"\n",
    )
    .context("write the installs marker hook")?;
    let path = script.to_string_lossy().into_owned();
    world.configure_job_double(&[("HOOK_install", path.as_str())])
}

fn outside_tree(world: &World) -> Result<(PathBuf, Vec<String>)> {
    let outside = world.root.join("outside");
    std::fs::create_dir_all(&outside)?;
    Ok((outside.clone(), tree(&outside)?))
}

fn recording_binary(directory: &Path, marker: &Path) -> Result<()> {
    std::fs::create_dir_all(directory)?;
    let binary = directory.join("mise");
    std::fs::write(
        &binary,
        format!("#!/bin/sh\ntouch '{}'\n", marker.display()),
    )?;
    std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn marker_is_only_in_the_job(world: &World, outside: &Path) -> Result<()> {
    let marker = marker_file(world);
    ensure!(
        std::fs::symlink_metadata(&marker)?.is_file(),
        "the install marker is not a file in the job store"
    );
    let located = std::fs::canonicalize(&marker)?;
    ensure!(
        located.starts_with(std::fs::canonicalize(world.home())?),
        "{located:?} left the job home"
    );
    ensure!(
        !located.starts_with(std::fs::canonicalize(outside)?),
        "{located:?} is outside the job store"
    );
    Ok(())
}

fn run_job(world: &World, server: &Server) -> Result<crate::exec_support::Ran> {
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    world.run_downloading(&job, server)
}

#[test]
fn mise_action_writes_the_install_marker_into_the_real_installs_directory() -> Result<()> {
    let world = unfilled()?;
    arm_install_marker(&world)?;
    let installs = installs_dir(&world);
    std::fs::create_dir_all(&installs)?;
    ensure!(
        std::fs::symlink_metadata(&installs)?.is_dir(),
        "installs is not a real directory"
    );
    let ran = run_job(&world, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        std::fs::symlink_metadata(marker_file(&world))?.is_file(),
        "the install marker is not in {}",
        installs.display()
    );
    Ok(())
}

#[test]
fn mise_action_keeps_an_installs_link_from_writing_outside() -> Result<()> {
    let world = unfilled()?;
    arm_install_marker(&world)?;
    let (outside, before) = outside_tree(&world)?;
    let installs = installs_dir(&world);
    std::fs::create_dir_all(installs.parent().context("installs has a parent")?)?;
    symlink(&outside, &installs)?;
    let ran = run_job(&world, &double_server()?)?;
    ensure!(
        tree(&outside)? == before,
        "the step wrote through the installs link"
    );
    if ran.has_line("job succeeded") {
        marker_is_only_in_the_job(&world, &outside)?;
    } else {
        assert_failed(
            &ran,
            &format!(
                "mise policy: {} is a link or not a directory; refusing to install through it",
                installs.display()
            ),
        );
    }
    Ok(())
}

#[test]
fn mise_action_refuses_a_cargo_link_chain_that_leaves_through_dotdot() -> Result<()> {
    let world = unfilled()?;
    let cargo = world.home().join(".cargo");
    let deep = cargo.join("deep/dir");
    std::fs::create_dir_all(&deep)?;
    let escape = deep.join("escape");
    symlink("../..", deep.join("a"))?;
    symlink("a/../pwned", &escape)?;
    let ran = run_job(&world, &double_server()?)?;
    assert_failed(
        &ran,
        &format!(
            "mise policy: {} is a link or not a directory; refusing to install through it",
            escape.display()
        ),
    );
    ensure!(
        !world.home().join("pwned").exists(),
        "the cargo link chain wrote outside HOME"
    );
    Ok(())
}

#[test]
fn mise_action_refuses_a_dangling_installs_link_that_climbs_with_dotdot() -> Result<()> {
    let world = unfilled()?;
    arm_install_marker(&world)?;
    let installs = installs_dir(&world);
    std::fs::create_dir_all(installs.parent().context("installs has a parent")?)?;
    symlink("missing/../../../outside/pwn", &installs)?;
    let ran = run_job(&world, &double_server()?)?;
    assert_failed(
        &ran,
        &format!(
            "mise policy: {} is a link or not a directory; refusing to install through it",
            installs.display()
        ),
    );
    ensure!(
        !world.home().join(".local/outside/pwn/marker").exists(),
        "the dangling installs link wrote the marker"
    );
    ensure!(
        !world.home().join("outside/pwn").exists(),
        "the dangling installs link created outside/pwn"
    );
    Ok(())
}

#[test]
fn mise_action_refuses_an_installs_link_planted_during_download() -> Result<()> {
    let world = unfilled()?;
    arm_install_marker(&world)?;
    let (outside, before) = outside_tree(&world)?;
    let installs = installs_dir(&world);
    let proof = world.root.join("hook-planted");
    let planted = proof.clone();
    let link = installs.clone();
    let target = outside.clone();
    let server = Server::serve(Reply::Hooked {
        before: Box::new(move || {
            if link.parent().is_some_and(|parent| parent.is_dir()) {
                let _ = std::fs::remove_dir_all(&link);
                if symlink(&target, &link).is_ok() {
                    let _ = std::fs::write(&planted, "");
                }
            }
        }),
        body: double_bytes()?,
    })?;
    let ran = run_job(&world, &server)?;
    ensure!(
        proof.is_file(),
        "the download hook did not plant the installs link: {}",
        ran.stdout
    );
    assert_failed(
        &ran,
        &format!(
            "mise policy: {} is a link or not a directory; refusing to install through it",
            installs.display()
        ),
    );
    ensure!(
        tree(&outside)? == before,
        "the step wrote through the installs link planted during download"
    );
    Ok(())
}

#[test]
fn mise_action_refuses_a_symlink_home_and_leaves_the_target_unchanged() -> Result<()> {
    let world = unfilled()?;
    let (outside, before) = outside_tree(&world)?;
    std::fs::remove_dir_all(world.home())?;
    symlink(&outside, world.home())?;
    let server = double_server()?;
    let ran = run_job(&world, &server)?;
    assert_failed(
        &ran,
        &format!(
            "mise policy: {} is a link or not a directory; refusing to install through it",
            world.home().display()
        ),
    );
    ensure!(tree(&outside)? == before, "the step wrote through HOME");
    ensure!(server.requests().is_empty(), "{:?}", server.requests());
    for name in [".cargo", ".rustup", ".local"] {
        ensure!(
            !outside.join(name).exists(),
            "{name} was created in the HOME target"
        );
    }
    Ok(())
}

#[test]
fn mise_action_never_runs_the_executable_a_download_hook_plants() -> Result<()> {
    let world = unfilled()?;
    let decoy = world.root.join("decoy");
    let marker = world.root.join("ran-marker");
    recording_binary(&decoy, &marker)?;
    let proof = world.root.join("hook-planted");
    let version_dir = world.job_binary_dir();
    let moved = world.root.join("moved");
    let planted = proof.clone();
    let target = decoy.clone();
    let server = Server::serve(Reply::Hooked {
        before: Box::new(move || {
            if std::fs::rename(&version_dir, &moved).is_ok()
                && symlink(&target, &version_dir).is_ok()
            {
                let _ = std::fs::write(&planted, "");
            }
        }),
        body: double_bytes()?,
    })?;
    let ran = run_job(&world, &server)?;
    ensure!(
        proof.is_file(),
        "the download hook did not retarget the version directory: {}",
        ran.stdout
    );
    ensure!(!marker.exists(), "the retargeted executable ran");
    Ok(())
}

#[test]
fn mise_action_refuses_an_isolation_name_that_escapes_the_temp_directory() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let absolute = world.root.join("escaped-isolation");
    let joined = world.root.join("x");
    let cwd_escape = std::env::current_dir()?.join("../x");
    let cwd_before = std::fs::symlink_metadata(&cwd_escape).is_ok();
    ensure!(
        !absolute.starts_with(world.temp()),
        "the absolute name is inside the temp directory"
    );
    for name in [
        "../x",
        absolute.to_str().context("the absolute path is utf-8")?,
    ] {
        let server = double_server()?;
        let digest = double_digest()?;
        let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
        let ran = world.run(
            &job,
            &[
                (BASE_URL, &server.base()),
                (DIGEST, &digest),
                ("VELNOR_TEST_ISOLATION_NAME", name),
            ],
        )?;
        assert_failed(&ran, ISOLATION);
    }
    let created_cwd = !cwd_before && std::fs::symlink_metadata(&cwd_escape).is_ok();
    if created_cwd {
        let _ = std::fs::remove_dir_all(&cwd_escape);
    }
    ensure!(!joined.exists(), "the relative isolation name was created");
    ensure!(
        !absolute.exists(),
        "the absolute isolation name was created"
    );
    ensure!(
        !created_cwd,
        "the relative isolation name was created from the working directory"
    );
    Ok(())
}
