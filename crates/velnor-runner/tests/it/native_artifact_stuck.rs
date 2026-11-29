// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use super::artifact_support::{fixture, spawn_path};
use super::exec_builder::{literal, mapping, run, wait_for_file, with};
use super::exec_support::Scratch;

const STUCK_LINE: &str = "a native step left a worker running past the cancellation grace; the job ends without running further steps";

fn job_with_a_gated_upload(scratch: &Scratch) -> Result<std::path::PathBuf> {
    let body = std::fs::read_to_string(fixture("artifact_upload")).context("read the fixture")?;
    let mut message: Value = serde_json::from_str(&body)?;
    message["Steps"][0]["Inputs"] =
        mapping(&[("name", literal("bundle")), ("path", literal("data.txt"))]);
    let after = with(
        run("after", "echo after-ran"),
        "Condition",
        json!("always()"),
    );
    message["Steps"]
        .as_array_mut()
        .context("the fixture has steps")?
        .push(after);
    let path = scratch.workspace().with_file_name("job.json");
    std::fs::create_dir_all(path.parent().context("a parent")?)?;
    std::fs::write(&path, serde_json::to_vec(&message)?)?;
    Ok(path)
}

#[test]
fn artifact_step_with_a_stuck_worker_ends_the_job() -> Result<()> {
    let scratch = Scratch::new()?;
    std::fs::create_dir_all(scratch.workspace())?;
    std::fs::write(scratch.workspace().join("data.txt"), b"payload")?;
    std::fs::create_dir_all(scratch.work_dir())?;
    let gate = scratch.work_dir().join("gate");
    ensure!(Command::new("mkfifo").arg(&gate).status()?.success());
    let mut reached = gate.clone().into_os_string();
    reached.push(".reached");
    let path = job_with_a_gated_upload(&scratch)?;
    let gate_text = gate.to_string_lossy();
    let running = spawn_path(
        &scratch,
        &path,
        &[
            ("VELNOR_CANCEL_GRACE_MS", "200"),
            ("VELNOR_TEST_BLOCK_BEFORE_OPEN", &gate_text),
        ],
    )?;
    wait_for_file(Path::new(&reached))?;

    running.terminate()?;
    let finished = running.finish("the runner to end the job")?;

    assert_eq!(finished.code, Some(1), "{}", finished.stdout);
    assert!(finished.stdout.contains(STUCK_LINE), "{}", finished.stdout);
    assert!(
        finished.stdout.contains("job cancelled"),
        "{}",
        finished.stdout
    );
    assert!(
        !finished.stdout.contains("after-ran"),
        "{}",
        finished.stdout
    );
    Ok(())
}
