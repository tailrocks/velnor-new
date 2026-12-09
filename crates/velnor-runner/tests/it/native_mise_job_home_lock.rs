// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::mise_job_home::{double_bytes, unfilled};
use crate::mise_server::{Reply, Server};
use crate::mise_world::{World, job_fixture};

const STALE: &str = ".mise-download-stale";

fn live_partial(world: &World) -> bool {
    std::fs::read_dir(world.job_binary_dir()).is_ok_and(|entries| {
        entries.filter_map(Result::ok).any(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .starts_with(".mise-download-")
                && entry.metadata().is_ok_and(|meta| meta.len() > 0)
        })
    })
}

#[test]
fn mise_action_removes_a_download_left_by_a_killed_job() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    std::fs::write(world.job_binary_dir().join(STALE), vec![0_u8; 4096])?;
    let server = Server::serve(Reply::Body(double_bytes()?))?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let ran = world.run_downloading(&job, &server)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        world.job_home_leftovers().is_empty(),
        "{:?}",
        world.job_home_leftovers()
    );
    ensure!(world.job_binary().is_file(), "the binary was not installed");
    Ok(())
}

#[test]
fn mise_action_waits_for_a_concurrent_download_and_then_sweeps_what_it_left() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let stalled = Server::serve(Reply::Stall {
        announced: 1 << 20,
        partial: vec![0; 4096],
    })?;
    let serving = Server::serve(Reply::Body(double_bytes()?))?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let mut first = world.start_downloading(&job, &stalled)?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !live_partial(&world) {
        if Instant::now() > deadline {
            bail!("the first download never started");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let second = world.start_downloading(&job, &serving)?;
    std::thread::sleep(Duration::from_millis(1500));
    ensure!(
        serving.requests().is_empty(),
        "the second job downloaded while the first held the directory: {:?}",
        serving.requests()
    );
    ensure!(live_partial(&world), "the live partial was removed");
    first.kill().context("kill the first job")?;
    first.wait().context("reap the first job")?;
    let ran = World::finish(second)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(serving.requests().len() == 1, "{:?}", serving.requests());
    ensure!(
        world.job_home_leftovers().is_empty(),
        "{:?}",
        world.job_home_leftovers()
    );
    ensure!(world.job_binary().is_file(), "the binary was not installed");
    Ok(())
}
