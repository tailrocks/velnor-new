// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::Command;
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use super::artifact_support::{Finished, JOB_RUN, OLD_JOB, Running, fixture, spawn_path, zip_of};
use super::disabled::{Opens, disabled};
use super::exec_builder::{expression, literal, mapping, run, wait_for_file, with};
use super::exec_support::Scratch;
use super::fake_results::FakeResults;

const STUCK_LINE: &str = "a native step left a worker running past the cancellation grace; the job ends without running further steps";

fn job_with_an_after_step(
    scratch: &Scratch,
    name: &str,
    results_url: &str,
    inputs: &[(&str, &str)],
    then: &[Value],
) -> Result<std::path::PathBuf> {
    let body = std::fs::read_to_string(fixture(name)).context("read the fixture")?;
    let mut message: Value = serde_json::from_str(&body)?;
    message["Resources"]["Endpoints"][0]["Data"]["ResultsServiceUrl"] = json!(results_url);
    let pairs: Vec<_> = inputs
        .iter()
        .map(|(key, value)| (*key, literal(value)))
        .collect();
    message["Steps"][0]["Inputs"] = mapping(&pairs);
    message["JobOutputs"] = mapping(&[("after", expression("steps.after.outcome"))]);
    let after = with(
        run("after", "echo after-ran"),
        "Condition",
        json!("always()"),
    );
    message["Steps"]
        .as_array_mut()
        .context("the fixture has steps")?
        .push(after);
    message["Steps"]
        .as_array_mut()
        .context("the fixture has steps")?
        .extend(then.iter().cloned());
    let path = scratch.workspace().with_file_name("job.json");
    std::fs::create_dir_all(path.parent().context("a parent")?)?;
    std::fs::write(&path, serde_json::to_vec(&message)?)?;
    Ok(path)
}

fn gate_in(scratch: &Scratch) -> Result<(std::path::PathBuf, std::path::PathBuf)> {
    std::fs::create_dir_all(scratch.work_dir())?;
    let gate = scratch.work_dir().join("gate");
    ensure!(Command::new("mkfifo").arg(&gate).status()?.success());
    let mut reached = gate.clone().into_os_string();
    reached.push(".reached");
    Ok((gate, reached.into()))
}

fn assert_ended_by_the_stuck_worker(finished: &super::artifact_support::Finished) {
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
    assert!(
        finished.stdout.contains("output after=skipped"),
        "{}",
        finished.stdout
    );
}

fn stuck_upload(
    scratch: &Scratch,
    then: &[Value],
    opens: &[(&str, &str)],
    gate_env: &str,
) -> Result<Running> {
    std::fs::create_dir_all(scratch.workspace())?;
    std::fs::write(scratch.workspace().join("data.txt"), b"payload")?;
    let (gate, reached) = gate_in(scratch)?;
    let path = job_with_an_after_step(
        scratch,
        "artifact_upload",
        "http://127.0.0.1:1",
        &[("name", "bundle"), ("path", "data.txt")],
        then,
    )?;
    let gate_text = gate.to_string_lossy();
    let mut process = vec![("VELNOR_CANCEL_GRACE_MS", "200"), (gate_env, &*gate_text)];
    process.extend_from_slice(opens);
    let running = spawn_path(scratch, &path, &process)?;
    wait_for_file(&reached)?;

    running.terminate()?;
    Ok(running)
}

fn stuck_upload_then(
    scratch: &Scratch,
    then: &[Value],
    opens: &[(&str, &str)],
) -> Result<Finished> {
    stuck_upload(scratch, then, opens, "VELNOR_TEST_BLOCK_BEFORE_OPEN")?
        .finish("the runner to end the job")
}

#[test]
fn artifact_step_with_a_stuck_worker_ends_the_job() -> Result<()> {
    let finished = stuck_upload_then(&Scratch::new()?, &[], &[])?;

    assert_ended_by_the_stuck_worker(&finished);
    Ok(())
}

#[test]
fn a_stuck_prepare_worker_ends_the_job() -> Result<()> {
    let running = stuck_upload(
        &Scratch::new()?,
        &[],
        &[],
        "VELNOR_TEST_ARTIFACT_PREPARE_GATE",
    )?;
    let finished = running.finish_within(
        Duration::from_secs(3),
        "the blocked artifact prepare to finish",
    )?;

    assert_ended_by_the_stuck_worker(&finished);
    Ok(())
}

#[test]
fn an_abandoned_disabled_step_is_not_evaluated_for_its_name() -> Result<()> {
    let scratch = Scratch::new()?;
    let opens = Opens::prepare(&scratch)?;
    let named_by = |step, file: &str| {
        with(
            step,
            "DisplayNameToken",
            expression(&format!("hashFiles('{file}')")),
        )
    };
    let then = [
        named_by(disabled("d", "unused"), "skipped.txt"),
        named_by(run("e", "echo e"), "ran.txt"),
    ];

    let finished = stuck_upload_then(
        &scratch,
        &then,
        &[("VELNOR_TEST_RECORD_OPENS", &opens.variable())],
    )?;

    assert_ended_by_the_stuck_worker(&finished);
    for line in ["step 3 skipped", "step 4 skipped"] {
        assert!(
            finished.stdout.contains(line),
            "{line}: {}",
            finished.stdout
        );
    }
    opens.assert_only_ran_was_opened()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn download_step_with_a_stuck_extraction_ends_the_job() -> Result<()> {
    let fake = FakeResults::start().await?;
    fake.seed(
        "ci-metrics-a",
        JOB_RUN,
        OLD_JOB,
        zip_of(&[("m.json", b"{\"a\":1}")])?,
    )?;
    let scratch = Scratch::new()?;
    let (gate, reached) = gate_in(&scratch)?;
    let path = job_with_an_after_step(
        &scratch,
        "artifact_download",
        &fake.url(),
        &[("pattern", "ci-metrics-*"), ("path", "restored")],
        &[],
    )?;
    let gate_text = gate.to_string_lossy();
    let running = spawn_path(
        &scratch,
        &path,
        &[
            ("VELNOR_CANCEL_GRACE_MS", "200"),
            ("VELNOR_TEST_BLOCK_BEFORE_OPEN", &gate_text),
        ],
    )?;
    wait_for_file(&reached)?;

    running.terminate()?;
    let finished = running.finish("the runner to end the job")?;

    assert_ended_by_the_stuck_worker(&finished);
    Ok(())
}
