// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::mise_double::{prepared, private_dirs};
use crate::mise_world::job_fixture;

const CANCEL_GRACE_MS: &str = "800";
const CANCEL_DEADLINE: Duration = Duration::from_secs(4);

struct RemoveMarker(PathBuf);

impl Drop for RemoveMarker {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn wait_for_marker(child: &mut Child, marker: &Path) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        if let Some(status) = child.try_wait().context("poll the runner")? {
            bail!("the runner exited before cleanup stalled: {status}");
        }
        if marker.exists() {
            return Ok(());
        }
        if Instant::now() > deadline {
            bail!("isolation cleanup never reached the stall marker");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn cancel_while_cleanup_stalled(mut child: Child, marker: &Path) -> Result<String> {
    wait_for_marker(&mut child, marker)?;
    let signalled = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .context("run kill")?;
    ensure!(signalled.success(), "kill failed");
    let deadline = Instant::now() + CANCEL_DEADLINE;
    while child.try_wait().context("poll the runner")?.is_none() {
        if Instant::now() > deadline {
            let _ = child.kill();
            let _ = child.wait();
            bail!("the runner did not exit after cancellation while cleanup was stalled");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output().context("wait for the runner")?;
    ensure!(
        output.status.code() == Some(1),
        "the runner exited with {:?}",
        output.status.code()
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

#[test]
fn mise_action_answers_cancellation_while_cleanup_is_stalled() -> Result<()> {
    let world = prepared()?;
    let marker = world.root.join("purge-stall");
    let _guard = RemoveMarker(marker.clone());
    let marker_text = marker.to_string_lossy().into_owned();
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let child = world.start(
        &job,
        &[
            ("VELNOR_TEST_MISE_PURGE_STALL", marker_text.as_str()),
            ("VELNOR_CANCEL_GRACE_MS", CANCEL_GRACE_MS),
        ],
    )?;
    let stdout = cancel_while_cleanup_stalled(child, &marker)?;
    ensure!(stdout.contains("step 1 cancelled"), "{stdout}");
    ensure!(stdout.contains("job cancelled"), "{stdout}");
    ensure!(!stdout.contains("step 1 failed"), "{stdout}");
    ensure!(!stdout.contains("past the cancellation grace"), "{stdout}");
    let remaining = private_dirs(&world)?;
    ensure!(
        remaining.is_empty(),
        "control directories survived cancellation: {remaining:?}"
    );
    Ok(())
}
