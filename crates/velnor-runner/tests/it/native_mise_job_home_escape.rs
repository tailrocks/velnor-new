// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::exec_support::Ran;
use crate::mise_double::prepared;
use crate::mise_job_home::{escape_refusal, tree, unfilled};
use crate::mise_world::{World, assert_failed, job_fixture};
use crate::native_mise_job_home_store::{double_server, plant, run_job};

const MAX_DEPTH: usize = 128;
const HOPS: usize = 40;
const MAX_REOPENS: usize = 4_096;
const FIFO_BUDGET: Duration = Duration::from_secs(20);

fn probe_installed(world: &World) -> Result<()> {
    ensure!(
        world.installs().join("probe").is_file(),
        "the install hook did not write the probe"
    );
    Ok(())
}

fn refused_without_running(world: &World, ran: &Ran, expected: &str) -> Result<()> {
    assert_failed(ran, expected);
    ensure!(
        world.mise_calls().is_empty(),
        "mise ran: {:?}",
        world.mise_calls()
    );
    ensure!(
        !world.installs().join("probe").exists(),
        "the install hook ran"
    );
    let outside = world.outside()?;
    ensure!(
        tree(&outside)?.len() == 1,
        "the outside directory changed: {:?}",
        tree(&outside)?
    );
    Ok(())
}

fn nested_installs(world: &World, directories: usize) -> Result<PathBuf> {
    let mut path = world.installs();
    for index in 1..=directories {
        path.push(format!("d{index}"));
    }
    std::fs::create_dir_all(&path)?;
    Ok(path)
}

#[test]
fn mise_action_scans_store_directories_up_to_the_depth_limit() -> Result<()> {
    let accepted = unfilled()?;
    accepted.arm_probe()?;
    let leaf = nested_installs(&accepted, MAX_DEPTH - 1)?;
    std::fs::write(leaf.join("ok"), "")?;
    plant(&leaf.join("internal"), "ok")?;
    let ran = run_job(&accepted, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    probe_installed(&accepted)?;

    let escaping = unfilled()?;
    escaping.arm_probe()?;
    let leaf = nested_installs(&escaping, MAX_DEPTH - 1)?;
    let outside = escaping.outside()?;
    let link = leaf.join("escape");
    plant(&link, &outside)?;
    let ran = run_job(&escaping, &double_server()?)?;
    refused_without_running(&escaping, &ran, &escape_refusal(&link))?;

    let too_deep = unfilled()?;
    too_deep.arm_probe()?;
    let leaf = nested_installs(&too_deep, MAX_DEPTH - 1)?;
    let extra = leaf.join("d128");
    std::fs::create_dir(&extra)?;
    let ran = run_job(&too_deep, &double_server()?)?;
    let expected = format!(
        "mise policy: {} exceeds the maximum directory depth ({MAX_DEPTH}); refusing to scan",
        extra.display()
    );
    refused_without_running(&too_deep, &ran, &expected)
}

fn hop_chain(world: &World, sub_target: &str) -> Result<PathBuf> {
    let installs = world.installs();
    std::fs::create_dir_all(&installs)?;
    std::fs::write(installs.join("ok"), "")?;
    for index in 1..=HOPS {
        let target = if index == HOPS {
            "ok".to_owned()
        } else {
            format!("l{}", index + 1)
        };
        plant(&installs.join(format!("l{index}")), target)?;
    }
    let link = installs.join("sub/l0");
    plant(&link, sub_target)?;
    Ok(link)
}

#[test]
fn mise_action_enforces_the_symlink_hop_limit() -> Result<()> {
    let accepted = unfilled()?;
    accepted.arm_probe()?;
    hop_chain(&accepted, "../l2")?;
    let ran = run_job(&accepted, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    probe_installed(&accepted)?;

    let refused = unfilled()?;
    refused.arm_probe()?;
    let link = hop_chain(&refused, "../l1")?;
    let ran = run_job(&refused, &double_server()?)?;
    refused_without_running(&refused, &ran, &escape_refusal(&link))
}

fn work_budget_links(world: &World, count: usize) -> Result<()> {
    let sub = world.installs().join("sub");
    std::fs::create_dir_all(&sub)?;
    std::fs::write(world.installs().join("ok"), "")?;
    for index in 0..count {
        symlink("../ok", sub.join(format!("s{index}")))
            .with_context(|| format!("link s{index}"))?;
    }
    Ok(())
}

#[test]
fn mise_action_enforces_the_symlink_work_budget() -> Result<()> {
    let accepted = unfilled()?;
    accepted.arm_probe()?;
    work_budget_links(&accepted, MAX_REOPENS)?;
    let ran = run_job(&accepted, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    probe_installed(&accepted)?;

    let refused = unfilled()?;
    refused.arm_probe()?;
    work_budget_links(&refused, MAX_REOPENS + 1)?;
    let ran = run_job(&refused, &double_server()?)?;
    ensure!(
        ran.lines().iter().any(|line| {
            line.starts_with("mise policy: ")
                && line.ends_with("exceeded the symlink resolution work budget; refusing to scan")
        }),
        "{}",
        ran.stdout
    );
    ensure!(ran.has_line("step 1 failed"), "{}", ran.stdout);
    ensure!(ran.has_line("job failed"), "{}", ran.stdout);
    ensure!(ran.code == Some(1), "{:?}", ran.code);
    ensure!(
        refused.mise_calls().is_empty(),
        "mise ran: {:?}",
        refused.mise_calls()
    );
    ensure!(
        !refused.installs().join("probe").exists(),
        "the install hook ran"
    );
    Ok(())
}

#[test]
fn mise_action_does_not_block_on_a_fifo_or_a_link_to_it() -> Result<()> {
    let world = unfilled()?;
    world.arm_probe()?;
    std::fs::create_dir_all(world.installs())?;
    let fifo = world.installs().join("pipe");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .context("run mkfifo")?;
    ensure!(made.success(), "mkfifo failed");
    plant(&world.installs().join("to-pipe"), "pipe")?;

    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let server = double_server()?;
    let mut child = world.start_downloading(&job, &server)?;
    let deadline = Instant::now() + FIFO_BUDGET;
    while child.try_wait().context("poll the runner")?.is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("the runner blocked on a FIFO inside the installs directory");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().context("wait for the runner")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    ensure!(output.status.success(), "{stdout}");
    ensure!(stdout.contains("job succeeded"), "{stdout}");
    probe_installed(&world)
}

const SCAN_CANCEL_GRACE_MS: &str = "8000";
const SCAN_CANCEL_DEADLINE: Duration = Duration::from_secs(4);

fn wait_for_scan_stall(child: &mut std::process::Child, marker: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().context("poll the runner")? {
            bail!("the runner exited before the scan stalled: {status}");
        }
        if marker.exists() {
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("the store scan never reached the stall marker");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn cancel_during_scan(mut child: std::process::Child, marker: &Path) -> Result<String> {
    wait_for_scan_stall(&mut child, marker)?;
    let signalled = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .context("run kill")?;
    ensure!(signalled.success(), "kill failed");
    let deadline = Instant::now() + SCAN_CANCEL_DEADLINE;
    while child.try_wait().context("poll the runner")?.is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let output = child.wait_with_output().context("wait for the runner")?;
            let stdout = String::from_utf8_lossy(&output.stdout);
            bail!(
                "the scan waited for the cancel grace instead of answering cancellation\n{stdout}"
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().context("wait for the runner")?;
    ensure!(
        output.status.code() == Some(1),
        "the runner exited with {:?}",
        output.status.code()
    );
    let stdout = String::from_utf8_lossy(&output.stdout).into_owned();
    ensure!(stdout.contains("step 1 cancelled"), "{stdout}");
    ensure!(stdout.contains("job cancelled"), "{stdout}");
    ensure!(!stdout.contains("step 1 failed"), "{stdout}");
    ensure!(!stdout.contains("past the cancellation grace"), "{stdout}");
    Ok(stdout)
}

#[test]
fn mise_action_answers_cancellation_while_scanning_the_job_store() -> Result<()> {
    let world = unfilled()?;
    world.arm_probe()?;
    let marker = world.root.join("scan-stall");
    let marker_text = marker.to_string_lossy().into_owned();
    let server = double_server()?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let child = world.start_downloading_with(
        &job,
        &server,
        &[
            ("VELNOR_TEST_MISE_SCAN_STALL", marker_text.as_str()),
            ("VELNOR_CANCEL_GRACE_MS", SCAN_CANCEL_GRACE_MS),
        ],
    )?;
    let _stdout = cancel_during_scan(child, &marker)?;
    ensure!(
        world.mise_calls().is_empty(),
        "mise ran: {:?}",
        world.mise_calls()
    );
    ensure!(
        !world.installs().join("probe").exists(),
        "the install hook ran"
    );
    Ok(())
}

#[test]
fn mise_action_answers_cancellation_while_scanning_host_shims() -> Result<()> {
    let world = prepared()?;
    let marker = world.root.join("scan-stall");
    let marker_text = marker.to_string_lossy().into_owned();
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let child = world.start(
        &job,
        &[
            ("VELNOR_TEST_MISE_SCAN_STALL", marker_text.as_str()),
            ("VELNOR_CANCEL_GRACE_MS", SCAN_CANCEL_GRACE_MS),
        ],
    )?;
    let _stdout = cancel_during_scan(child, &marker)?;
    ensure!(
        world.mise_calls().is_empty(),
        "mise ran: {:?}",
        world.mise_calls()
    );
    Ok(())
}
