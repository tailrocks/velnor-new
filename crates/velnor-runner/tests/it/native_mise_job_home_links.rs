// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{PermissionsExt, symlink};

use anyhow::{Context, Result, ensure};

use crate::mise_job_home::{double_bytes, tree, unfilled};
use crate::mise_server::{Reply, Server};
use crate::mise_world::{VERSION, World, assert_failed, job_fixture};

fn double_server() -> Result<Server> {
    Server::serve(Reply::Body(double_bytes()?))
}

fn plant_pinned_binary(outside: &std::path::Path) -> Result<()> {
    let pinned = outside.join("mise").join(VERSION);
    std::fs::create_dir_all(&pinned)?;
    std::fs::write(pinned.join("mise"), double_bytes()?)?;
    std::fs::set_permissions(pinned.join("mise"), std::fs::Permissions::from_mode(0o755))?;
    Ok(())
}

fn linked_world(link: &str, with_pinned_binary: bool) -> Result<World> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let outside = world.root.join("outside");
    std::fs::create_dir_all(&outside)?;
    if with_pinned_binary {
        plant_pinned_binary(&outside)?;
    }
    let at = world.home().join(link);
    if at.symlink_metadata().is_ok() {
        std::fs::remove_dir_all(&at)?;
    }
    std::fs::create_dir_all(at.parent().context("a link needs a parent")?)?;
    symlink(&outside, &at)?;
    Ok(world)
}

#[test]
fn mise_action_refuses_a_link_at_a_home_leaf_and_writes_nothing_through_it() -> Result<()> {
    let version_directory = format!(".local/share/velnor/mise/{VERSION}");
    for link in [
        ".cargo",
        ".rustup",
        ".local/share/mise",
        ".local/share/velnor",
        ".local/share/velnor/mise",
        version_directory.as_str(),
    ] {
        for with_pinned_binary in [false, true] {
            let world = linked_world(link, with_pinned_binary)?;
            let outside = world.root.join("outside");
            let before = tree(&outside)?;
            let server = double_server()?;
            let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
            let ran = world.run_downloading(&job, &server)?;
            let refusal = format!(
                "mise policy: {} is a link or not a directory; refusing to install through it",
                world.home().join(link).display()
            );
            assert_failed(&ran, &refusal);
            ensure!(
                tree(&outside)? == before,
                "{link} {with_pinned_binary}: the step wrote through the link: {:?}",
                tree(&outside)?
            );
            ensure!(
                server.requests().is_empty(),
                "{link} {with_pinned_binary}: {:?}",
                server.requests()
            );
        }
    }
    Ok(())
}

#[test]
fn mise_action_never_writes_outside_when_the_version_directory_is_swapped_mid_download()
-> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let outside = world.root.join("outside");
    std::fs::create_dir_all(&outside)?;
    let moved = world.root.join("moved");
    let (version_dir, target, destination) =
        (world.job_binary_dir(), outside.clone(), moved.clone());
    let server = Server::serve(Reply::Hooked {
        before: Box::new(move || {
            let _ = std::fs::rename(&version_dir, &destination);
            let _ = symlink(&target, &version_dir);
        }),
        body: double_bytes()?,
    })?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let ran = world.run_downloading(&job, &server)?;
    ensure!(
        std::fs::read_dir(&outside)?.next().is_none(),
        "the download wrote outside: {:?}",
        tree(&outside)?
    );
    ensure!(
        moved.join("mise").is_file(),
        "the binary is not in the moved directory: {}",
        ran.stdout
    );
    Ok(())
}
