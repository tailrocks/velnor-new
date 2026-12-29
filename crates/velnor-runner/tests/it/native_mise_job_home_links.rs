// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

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

fn planted_destination(world: &World) -> Result<(Vec<u8>, u64, u64, u32)> {
    let destination = world.job_binary();
    let bytes = b"sentinel".to_vec();
    std::fs::write(&destination, &bytes)?;
    std::fs::set_permissions(&destination, std::fs::Permissions::from_mode(0o644))?;
    let meta = std::fs::symlink_metadata(&destination)?;
    Ok((bytes, meta.dev(), meta.ino(), meta.permissions().mode()))
}

fn wait_for_partial(world: &World, child: &mut std::process::Child) -> Result<std::path::PathBuf> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().context("poll the runner")? {
            bail!("the runner exited before the partial was written: {status}");
        }
        let found = std::fs::read_dir(world.job_binary_dir())
            .ok()
            .and_then(|entries| {
                entries.filter_map(Result::ok).find(|entry| {
                    entry
                        .file_name()
                        .to_string_lossy()
                        .starts_with(".mise-download-")
                        && entry.metadata().is_ok_and(|meta| meta.len() > 0)
                })
            });
        if let Some(entry) = found {
            return Ok(entry.path());
        }
        if Instant::now() > deadline {
            bail!("the download partial never appeared");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[test]
fn mise_action_refuses_a_partial_swapped_mid_download_and_keeps_the_destination() -> Result<()> {
    let body = double_bytes()?;
    let split = body.len() / 2;
    for (label, as_link) in [("file", false), ("link", true)] {
        let world = unfilled()?;
        world.configure_job_double(&[])?;
        let (sentinel, device, inode, mode) = planted_destination(&world)?;
        let release = Arc::new((Mutex::new(false), Condvar::new()));
        let server = Server::serve(Reply::Split {
            first: body[..split].to_vec(),
            rest: body[split..].to_vec(),
            release: Arc::clone(&release),
        })?;
        let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
        let mut child = world.start_downloading(&job, &server)?;
        let partial = wait_for_partial(&world, &mut child)?;
        let kept = world.root.join("kept");
        std::fs::rename(&partial, &kept)?;
        if as_link {
            symlink(&kept, &partial)?;
        } else {
            std::fs::write(&partial, b"attacker")?;
        }
        {
            let (lock, ready) = &*release;
            *lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = true;
            ready.notify_all();
        }
        let ran = World::finish(child)?;
        assert_failed(
            &ran,
            "mise policy: mise is a link or not the verified file; refusing to install through it",
        );
        ensure!(
            std::fs::symlink_metadata(&partial).is_err(),
            "{label}: the partial path was left behind"
        );
        ensure!(
            std::fs::read(&kept)? == body,
            "{label}: the kept original did not receive the whole download"
        );
        let destination = std::fs::read(world.job_binary())
            .with_context(|| format!("{label}: the pre-existing destination was removed"))?;
        ensure!(
            destination == sentinel,
            "{label}: the pre-existing destination changed"
        );
        let after = std::fs::symlink_metadata(world.job_binary())?;
        ensure!(
            (after.dev(), after.ino(), after.permissions().mode()) == (device, inode, mode),
            "{label}: the pre-existing destination inode or mode changed"
        );
        ensure!(
            world.mise_calls().is_empty(),
            "{label}: mise ran: {:?}",
            world.mise_calls()
        );
        ensure!(
            world.job_home_leftovers().is_empty(),
            "{label}: {:?}",
            world.job_home_leftovers()
        );
    }
    Ok(())
}
