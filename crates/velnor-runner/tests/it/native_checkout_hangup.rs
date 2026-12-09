// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Command};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::{Duration, Instant};

use anyhow::{Context, Error, Result, bail};

use velnor_runner::exec::CANCEL_GRACE;

use crate::exec_support::{Ran, Scratch};
use crate::native_checkout::{Rig, finish};

const START_DEADLINE: Duration = Duration::from_secs(30);
const STDERR_DEADLINE: Duration = Duration::from_secs(5);
const STEP_ONE_START: &str = "step 1 start:";
const LOCK_WAIT_MARKER: &str = "VELNOR_TEST_LOCK_WAIT_MARKER";

pub(crate) struct Watched {
    lines: Vec<String>,
    rest: Receiver<String>,
}

fn read_lines(stdout: ChildStdout, sender: &Sender<String>) {
    let mut reader = BufReader::new(stdout);
    let mut buffer = Vec::new();
    loop {
        buffer.clear();
        match reader.read_until(b'\n', &mut buffer) {
            Ok(0) | Err(_) => return,
            Ok(_) => {
                let text = String::from_utf8_lossy(&buffer);
                let line = text.trim_end_matches(['\n', '\r']).to_owned();
                if sender.send(line).is_err() {
                    return;
                }
            }
        }
    }
}

fn read_stderr(runner: &mut Child) -> String {
    let Some(mut pipe) = runner.stderr.take() else {
        return String::new();
    };
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        let _ = pipe.read_to_end(&mut bytes);
        let _ = sender.send(bytes);
    });
    receiver.recv_timeout(STDERR_DEADLINE).map_or_else(
        |_| String::new(),
        |bytes| String::from_utf8_lossy(&bytes).into_owned(),
    )
}

fn stalled(runner: &mut Child, what: &str, why: &str, lines: &[String]) -> Error {
    let _ = runner.kill();
    let status = runner.wait();
    let stderr = read_stderr(runner);
    anyhow::anyhow!(
        "the runner never {what} ({why}): {lines:?}\nexit: {status:?}\nstderr: {stderr}"
    )
}

fn wait_for_lock_wait(runner: &mut Child, marker: &Path, watched: &Watched) -> Result<()> {
    let deadline = Instant::now() + START_DEADLINE;
    while !marker.exists() {
        let why = if runner.try_wait()?.is_some() {
            "it exited"
        } else if Instant::now() > deadline {
            "the deadline passed"
        } else {
            std::thread::sleep(Duration::from_millis(50));
            continue;
        };
        return Err(stalled(
            runner,
            "reached the mirror lock wait",
            why,
            &watched.lines,
        ));
    }
    Ok(())
}

pub(crate) fn wait_for_step_start(runner: &mut Child) -> Result<Watched> {
    let stdout = runner
        .stdout
        .take()
        .context("the runner stdout is not piped")?;
    let (sender, rest) = mpsc::channel();
    std::thread::spawn(move || read_lines(stdout, &sender));
    let deadline = Instant::now() + START_DEADLINE;
    let mut lines = Vec::new();
    loop {
        let wait = deadline.saturating_duration_since(Instant::now());
        match rest.recv_timeout(wait) {
            Ok(line) => {
                let started = line.starts_with(STEP_ONE_START);
                lines.push(line);
                if started {
                    return Ok(Watched { lines, rest });
                }
            }
            Err(failure) => {
                let why = match failure {
                    RecvTimeoutError::Timeout => "the deadline passed",
                    RecvTimeoutError::Disconnected => "its stdout closed",
                };
                return Err(stalled(runner, "started step 1", why, &lines));
            }
        }
    }
}

pub(crate) fn finish_after(runner: Child, watched: Watched) -> Result<Ran> {
    let ran = finish(runner)?;
    let mut lines = watched.lines;
    lines.extend(watched.rest.iter());
    let mut stdout = lines.join("\n");
    stdout.push('\n');
    Ok(Ran { stdout, ..ran })
}

pub(crate) fn exits_cancelled_while_the_mirror_lock_is_held(rig: &Rig, job: &Path) -> Result<()> {
    let mut lock_path = rig.mirror().into_os_string();
    lock_path.push(".lock");
    let lock_path = PathBuf::from(lock_path);
    std::fs::create_dir_all(lock_path.parent().context("lock parent")?)?;
    let holder = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock_path)?;
    holder.lock()?;
    for signal in ["-TERM", "-INT", "-HUP"] {
        let scratch = Scratch::new()?;
        let marker = rig.root.join(format!("lock-wait{signal}"));
        let marker_text = marker.to_string_lossy().into_owned();
        let mut runner = rig.start_env(job, &scratch, &[(LOCK_WAIT_MARKER, &marker_text)])?;
        let watched = wait_for_step_start(&mut runner)?;
        wait_for_lock_wait(&mut runner, &marker, &watched)?;
        assert!(runner.try_wait()?.is_none(), "the runner did not wait");
        let signalled = Command::new("kill")
            .args([signal, &runner.id().to_string()])
            .status()
            .context("run kill")?;
        assert!(signalled.success());
        let deadline = Instant::now() + CANCEL_GRACE.saturating_sub(Duration::from_secs(1));
        while runner.try_wait()?.is_none() {
            if Instant::now() > deadline {
                let _ = runner.kill();
                let _ = runner.wait();
                bail!("the runner did not exit on {signal} while the mirror lock was held");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let ran = finish_after(runner, watched)?;
        assert_eq!(
            ran.code,
            Some(1),
            "{signal}: {}\n{}",
            ran.stdout,
            ran.stderr
        );
        assert!(ran.has_line("step 1 cancelled"), "{signal}: {}", ran.stdout);
        assert!(!ran.has_line("step 1 failed"), "{signal}: {}", ran.stdout);
    }
    drop(holder);
    Ok(())
}
