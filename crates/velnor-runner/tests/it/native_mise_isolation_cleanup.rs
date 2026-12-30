// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::mise_double::{prepared, private_dirs};
use crate::mise_world::{World, job_fixture};

const CANCEL_GRACE_MS: &str = "800";
const CANCEL_DEADLINE: Duration = Duration::from_secs(4);
const SETUP_DEADLINE: Duration = Duration::from_secs(20);
const ISOLATION_NAME: &str = "velnor-mise-test";

struct RemoveMarker(PathBuf);

impl Drop for RemoveMarker {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

struct Runner(Option<Child>);

impl Runner {
    fn new(child: Child) -> Self {
        Self(Some(child))
    }

    fn child(&mut self) -> Result<&mut Child> {
        self.0.as_mut().context("the runner was already taken")
    }

    fn wait_output(&mut self) -> Result<Output> {
        let child = self.0.take().context("the runner was already taken")?;
        child.wait_with_output().context("wait for the runner")
    }
}

impl Drop for Runner {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

fn wait_for_marker(runner: &mut Runner, marker: &Path, label: &str) -> Result<()> {
    let deadline = Instant::now() + SETUP_DEADLINE;
    loop {
        if let Some(status) = runner.child()?.try_wait().context("poll the runner")? {
            bail!("the runner exited before the {label} marker: {status}");
        }
        if marker.exists() {
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("the {label} marker never appeared");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn wait_until_gone(runner: &mut Runner, path: &Path) -> Result<()> {
    let deadline = Instant::now() + SETUP_DEADLINE;
    loop {
        if !path.exists() {
            return Ok(());
        }
        if let Some(status) = runner.child()?.try_wait().context("poll the runner")? {
            bail!(
                "the runner exited before {} was removed: {status}",
                path.display()
            );
        }
        if Instant::now() > deadline {
            bail!(
                "{} was not removed while cleanup was paused",
                path.display()
            );
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn terminate(runner: &mut Runner) -> Result<()> {
    let signalled = Command::new("kill")
        .args(["-TERM", &runner.child()?.id().to_string()])
        .status()
        .context("run kill")?;
    ensure!(signalled.success(), "kill failed");
    Ok(())
}

fn finish_cancelled(mut runner: Runner) -> Result<String> {
    let deadline = Instant::now() + CANCEL_DEADLINE;
    while runner
        .child()?
        .try_wait()
        .context("poll the runner")?
        .is_none()
    {
        if Instant::now() > deadline {
            bail!("the runner did not exit within the cancellation deadline");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = runner.wait_output()?;
    ensure!(
        output.status.code() == Some(1),
        "the runner exited with {:?}",
        output.status.code()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn assert_cancelled(stdout: &str, world: &World) -> Result<()> {
    ensure!(stdout.contains("step 1 cancelled"), "{stdout}");
    ensure!(stdout.contains("job cancelled"), "{stdout}");
    ensure!(!stdout.contains("step 1 failed"), "{stdout}");
    let remaining = private_dirs(world)?;
    ensure!(
        remaining.is_empty(),
        "control directories survived cancellation: {remaining:?}"
    );
    Ok(())
}

#[test]
fn mise_action_answers_cancellation_while_cleanup_is_stalled() -> Result<()> {
    let world = prepared()?;
    let worker = world.root.join("purge-stall");
    let _guard = RemoveMarker(worker.clone());
    let marker_text = worker.to_string_lossy().into_owned();
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let mut runner = Runner::new(world.start(
        &job,
        &[
            ("VELNOR_TEST_MISE_PURGE_STALL", marker_text.as_str()),
            ("VELNOR_CANCEL_GRACE_MS", CANCEL_GRACE_MS),
        ],
    )?);
    wait_for_marker(&mut runner, &worker, "cleanup stall")?;
    terminate(&mut runner)?;
    let stdout = finish_cancelled(runner)?;
    ensure!(!stdout.contains("past the cancellation grace"), "{stdout}");
    assert_cancelled(&stdout, &world)
}

#[test]
fn concurrent_cleanup_converges_when_entries_vanish() -> Result<()> {
    let world = prepared()?;
    let worker = world.root.join("worker-stall");
    let control = world.root.join("control-pause");
    let _worker_guard = RemoveMarker(worker.clone());
    let _control_guard = RemoveMarker(control.clone());
    let worker_text = worker.to_string_lossy().into_owned();
    let control_text = control.to_string_lossy().into_owned();
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let mut runner = Runner::new(world.start(
        &job,
        &[
            ("VELNOR_TEST_ISOLATION_NAME", ISOLATION_NAME),
            ("VELNOR_TEST_MISE_PURGE_STALL", worker_text.as_str()),
            ("VELNOR_CANCEL_GRACE_MS", CANCEL_GRACE_MS),
            ("VELNOR_TEST_PURGE_PAUSE_NAME", ISOLATION_NAME),
            ("VELNOR_TEST_PURGE_PAUSE_MARKER", control_text.as_str()),
        ],
    )?);
    wait_for_marker(&mut runner, &worker, "worker stall")?;
    terminate(&mut runner)?;
    wait_for_marker(&mut runner, &control, "control pause")?;
    let root = world.calls().first().context("no mise call")?.root();
    std::fs::remove_file(&worker).context("release the worker purge")?;
    wait_until_gone(&mut runner, &root)?;
    std::fs::remove_file(&control).context("release the control purge")?;
    let stdout = finish_cancelled(runner)?;
    assert_cancelled(&stdout, &world)
}

#[test]
fn concurrent_cleanup_converges_when_deep_entries_hoist() -> Result<()> {
    let world = prepared()?;
    let worker = world.root.join("worker-stall");
    let control = world.root.join("control-pause");
    let hoist = world.root.join("hoist-stall");
    let _worker_guard = RemoveMarker(worker.clone());
    let _control_guard = RemoveMarker(control.clone());
    let _hoist_guard = RemoveMarker(hoist.clone());
    let worker_text = worker.to_string_lossy().into_owned();
    let control_text = control.to_string_lossy().into_owned();
    let hoist_text = hoist.to_string_lossy().into_owned();
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let mut runner = Runner::new(world.start(
        &job,
        &[
            ("VELNOR_TEST_ISOLATION_NAME", ISOLATION_NAME),
            ("VELNOR_TEST_ISOLATION_DEEP", "40"),
            ("VELNOR_TEST_MISE_PURGE_STALL", worker_text.as_str()),
            ("VELNOR_CANCEL_GRACE_MS", CANCEL_GRACE_MS),
            ("VELNOR_TEST_PURGE_PAUSE_NAME", ISOLATION_NAME),
            ("VELNOR_TEST_PURGE_PAUSE_MARKER", control_text.as_str()),
            ("VELNOR_TEST_PURGE_HOIST_STALL", hoist_text.as_str()),
        ],
    )?);
    wait_for_marker(&mut runner, &worker, "worker stall")?;
    terminate(&mut runner)?;
    wait_for_marker(&mut runner, &control, "control pause")?;
    std::fs::remove_file(&worker).context("release the worker purge")?;
    wait_for_marker(&mut runner, &hoist, "hoist stall")?;
    std::fs::remove_file(&control).context("release the control purge")?;
    let stdout = finish_cancelled(runner)?;
    assert_cancelled(&stdout, &world)
}

#[test]
fn concurrent_cleanup_converges_when_rename_loses_its_source() -> Result<()> {
    let world = prepared()?;
    let worker = world.root.join("worker-stall");
    let control = world.root.join("control-pause");
    let rename = world.root.join("rename-stall");
    let _worker_guard = RemoveMarker(worker.clone());
    let _control_guard = RemoveMarker(control.clone());
    let _rename_guard = RemoveMarker(rename.clone());
    let worker_text = worker.to_string_lossy().into_owned();
    let control_text = control.to_string_lossy().into_owned();
    let rename_text = rename.to_string_lossy().into_owned();
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let mut runner = Runner::new(world.start(
        &job,
        &[
            ("VELNOR_TEST_ISOLATION_NAME", ISOLATION_NAME),
            ("VELNOR_TEST_ISOLATION_DEEP", "40"),
            ("VELNOR_TEST_MISE_PURGE_STALL", worker_text.as_str()),
            ("VELNOR_CANCEL_GRACE_MS", CANCEL_GRACE_MS),
            ("VELNOR_TEST_PURGE_PAUSE_NAME", ISOLATION_NAME),
            ("VELNOR_TEST_PURGE_PAUSE_MARKER", control_text.as_str()),
            ("VELNOR_TEST_PURGE_RENAME_STALL", rename_text.as_str()),
        ],
    )?);
    wait_for_marker(&mut runner, &worker, "worker stall")?;
    terminate(&mut runner)?;
    wait_for_marker(&mut runner, &control, "control pause")?;
    std::fs::remove_file(&control).context("release the control purge")?;
    wait_for_marker(&mut runner, &rename, "rename stall")?;
    let root = world.calls().first().context("no mise call")?.root();
    std::fs::remove_file(&worker).context("release the worker purge")?;
    wait_until_gone(&mut runner, &root)?;
    std::fs::remove_file(&rename).context("release the rename purge")?;
    let stdout = finish_cancelled(runner)?;
    assert_cancelled(&stdout, &world)
}
