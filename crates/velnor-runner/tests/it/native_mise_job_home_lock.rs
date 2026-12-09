// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::mise_job_home::{double_bytes, unfilled};
use crate::mise_server::{Reply, Server};
use crate::mise_world::{World, assert_failed, job_fixture};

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

#[cfg(target_os = "linux")]
fn holds_open(pid: u32, directory: &Path) -> bool {
    std::fs::read_dir(format!("/proc/{pid}/fd")).is_ok_and(|entries| {
        entries
            .filter_map(Result::ok)
            .any(|entry| std::fs::read_link(entry.path()).is_ok_and(|target| target == directory))
    })
}

#[cfg(not(target_os = "linux"))]
fn holds_open(pid: u32, directory: &Path) -> bool {
    std::process::Command::new("lsof")
        .args(["-Fn", "-p", &pid.to_string()])
        .output()
        .is_ok_and(|output| {
            String::from_utf8_lossy(&output.stdout).lines().any(|line| {
                line.strip_prefix('n')
                    .is_some_and(|name| Path::new(name) == directory)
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
    let directory = std::fs::canonicalize(world.job_binary_dir())?;
    let deadline = Instant::now() + Duration::from_secs(20);
    while !holds_open(second.id(), &directory) {
        if Instant::now() > deadline {
            bail!("the second job never opened the download directory");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(500));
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

#[test]
fn mise_action_removes_an_empty_directory_planted_under_a_download_name() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    std::fs::create_dir(world.job_binary_dir().join(STALE))?;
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
fn mise_action_refuses_a_non_empty_directory_planted_under_a_download_name() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let planted = world.job_binary_dir().join(STALE);
    std::fs::create_dir(&planted)?;
    std::fs::write(planted.join("kept"), b"data")?;
    let server = Server::serve(Reply::Body(double_bytes()?))?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let ran = world.run_downloading(&job, &server)?;
    let refusal = format!(
        "mise policy: {} is a directory that is not empty; remove it and retry",
        planted.display()
    );
    assert_failed(&ran, &refusal);
    ensure!(
        planted.join("kept").is_file(),
        "the planted file was removed"
    );
    ensure!(server.requests().is_empty(), "{:?}", server.requests());
    Ok(())
}
