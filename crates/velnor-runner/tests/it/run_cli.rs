// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::fd::AsRawFd;
use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use rustix::process::{Pid, Signal, kill_process};
use tokio::process::{Child, Command};
use velnor_runner::broker_testing::{TestBroker, start as start_broker};

use super::exec_builder::{BACKGROUND_SLEEP, assert_gone, pid_from};
use super::exec_support::{Scratch, fixture_path, scrub_tool_cache};
use super::lifecycle_support::{fixture_job, job_replacing};
use super::support::mock_github::{Behavior, MockGithub, Online, SESSION_ID};

const EXIT_BUDGET: Duration = Duration::from_secs(20);

pub(crate) async fn velnor_runner(arguments: &[&str]) -> Result<Output> {
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-runner"));
    scrub_tool_cache(command.as_std_mut());
    command
        .args(arguments)
        .output()
        .await
        .context("run velnor-runner")
}

pub(crate) struct Started {
    pub(crate) child: Child,
    pub(crate) _broker: TestBroker,
    pub(crate) jit_file: PathBuf,
    pub(crate) work_dir: PathBuf,
}

pub(crate) fn start_runner(mock: &MockGithub, scratch: &Scratch) -> Result<Started> {
    start_runner_with(mock, scratch, None, &[])
}

pub(crate) fn start_runner_with(
    mock: &MockGithub,
    scratch: &Scratch,
    umask: Option<&str>,
    environment: &[(&str, &Path)],
) -> Result<Started> {
    start_runner_served(scratch, umask, environment, &mock.facts_json()?, mock.jit())
}

pub(crate) fn start_runner_served(
    scratch: &Scratch,
    umask: Option<&str>,
    environment: &[(&str, &Path)],
    facts_json: &str,
    jit: &str,
) -> Result<Started> {
    std::fs::create_dir_all(scratch.work_dir())?;
    let store = environment
        .iter()
        .find(|(name, _)| *name == "VELNOR_STORE_ROOT")
        .map_or_else(
            || scratch.work_dir().join("store"),
            |(_, path)| path.to_path_buf(),
        );
    let (broker, socket) = start_broker(facts_json, &store)?;
    let jit_file = scratch.work_dir().join("jit.txt");
    std::fs::write(&jit_file, jit)?;
    let work_dir = scratch.work_dir().join("job");
    let mut command = match umask {
        Some(umask) => {
            let mut command = Command::new("sh");
            command
                .arg("-c")
                .arg(format!("umask {umask}; exec \"$0\" \"$@\""))
                .arg(env!("CARGO_BIN_EXE_velnor-runner"));
            command
        }
        None => Command::new(env!("CARGO_BIN_EXE_velnor-runner")),
    };
    scrub_tool_cache(command.as_std_mut());
    let child = command
        .envs(environment.iter().copied())
        .env("VELNOR_BROKER_FD", socket.as_raw_fd().to_string())
        .arg("run")
        .arg("--jit")
        .arg(format!("@{}", jit_file.display()))
        .arg("--work-dir")
        .arg(&work_dir)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("start velnor-runner")?;
    drop(socket);
    Ok(Started {
        child,
        _broker: broker,
        jit_file,
        work_dir,
    })
}

pub(crate) async fn until<T>(
    what: &str,
    mut probe: impl FnMut() -> Result<Option<T>>,
) -> Result<T> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        if let Some(found) = probe()? {
            return Ok(found);
        }
        if Instant::now() > deadline {
            bail!("{what} never happened");
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

pub(crate) async fn signal_and_wait(started: Started, signal: Signal) -> Result<Output> {
    let runner = started.child.id().context("the runner pid")?;
    let runner = Pid::from_raw(i32::try_from(runner)?).context("a valid runner pid")?;
    kill_process(runner, signal).context("send the signal")?;
    tokio::time::timeout(EXIT_BUDGET, started.child.wait_with_output())
        .await
        .context("the runner exited after the signal")?
        .context("wait for the runner")
}

fn control_entry(entry: &std::fs::DirEntry) -> bool {
    entry
        .file_name()
        .to_string_lossy()
        .starts_with(".velnor-command-")
}

pub(crate) fn temp_file(work_dir: &Path, name: &str) -> Result<Option<PathBuf>> {
    let root = work_dir.join("temp");
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("read {}", root.display())),
    };
    for entry in entries {
        let entry = entry?;
        if control_entry(&entry) {
            continue;
        }
        let path = entry.path().join(name);
        if path.exists() {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

pub(crate) fn temp_directory(work_dir: &Path) -> Result<Option<PathBuf>> {
    let root = work_dir.join("temp");
    let entries = match std::fs::read_dir(&root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error).with_context(|| format!("read {}", root.display())),
    };
    for entry in entries {
        let entry = entry?;
        if control_entry(&entry) {
            continue;
        }
        let path = entry.path();
        if path.is_dir() {
            return Ok(Some(path));
        }
    }
    Ok(None)
}

#[tokio::test]
async fn run_cli_requires_jit_argument() -> Result<()> {
    let output = velnor_runner(&["run"]).await?;

    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("--jit"));
    Ok(())
}

#[tokio::test]
async fn run_cli_runs_the_job_of_a_jit_file() -> Result<()> {
    let job = serde_json::from_str(&std::fs::read_to_string(fixture_path("hello"))?)?;
    let mock = MockGithub::start(job, Behavior::default()).await?;
    let scratch = Scratch::new()?;
    let started = start_runner(&mock, &scratch)?;
    let jit_file = started.jit_file.clone();

    let output = tokio::time::timeout(EXIT_BUDGET, started.child.wait_with_output())
        .await
        .context("the runner exited")??;

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(mock.complete_request()?["conclusion"], "succeeded");
    assert!(!jit_file.exists(), "the JIT file holds the RSA key");
    Ok(())
}

#[tokio::test]
async fn run_cli_deletes_the_jit_file_once_it_is_read() -> Result<()> {
    let mock = MockGithub::start(fixture_job("hello", None)?, Behavior::default()).await?;
    let scratch = Scratch::new()?;
    let facts = mock.facts_json()?;
    let started = start_runner_served(&scratch, None, &[], &facts, "not-base64")?;
    let jit_file = started.jit_file.clone();

    let output = tokio::time::timeout(EXIT_BUDGET, started.child.wait_with_output())
        .await
        .context("the runner exited")??;

    assert_eq!(output.status.code(), Some(1));
    assert!(
        String::from_utf8_lossy(&output.stderr).contains("decode encoded_jit_config"),
        "the file was read before it was deleted"
    );
    assert!(!jit_file.exists(), "the JIT file holds the RSA key");
    Ok(())
}

#[tokio::test]
async fn run_cli_refuses_a_jit_file_that_is_a_symlink() -> Result<()> {
    let mock = MockGithub::start(fixture_job("hello", None)?, Behavior::default()).await?;
    let scratch = Scratch::new()?;
    std::fs::create_dir_all(scratch.work_dir())?;
    let real = scratch.work_dir().join("real.jit");
    let link = scratch.work_dir().join("link.jit");
    std::fs::write(&real, mock.jit())?;
    std::os::unix::fs::symlink(&real, &link)?;

    let output = velnor_runner(&["run", "--jit", &format!("@{}", link.display())]).await?;

    assert_eq!(output.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&output.stderr).contains("symbolic link"));
    assert_eq!(std::fs::read_to_string(&real)?, mock.jit());
    assert!(mock.server.requests()?.is_empty(), "the runner went on");
    Ok(())
}

#[tokio::test]
async fn run_cli_refuses_to_start_when_the_jit_file_cannot_be_deleted() -> Result<()> {
    use std::os::unix::fs::PermissionsExt;

    if rustix::process::geteuid().is_root() {
        bail!("the directory permission below does not bind root; run the test as a normal user");
    }
    let mock = MockGithub::start(fixture_job("hello", None)?, Behavior::default()).await?;
    let scratch = Scratch::new()?;
    let directory = scratch.work_dir().join("sealed");
    std::fs::create_dir_all(&directory)?;
    let jit_file = directory.join("jit.txt");
    std::fs::write(&jit_file, mock.jit())?;
    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o555))?;

    let output = velnor_runner(&["run", "--jit", &format!("@{}", jit_file.display())]).await;

    std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o755))?;
    let output = output?;
    assert_ne!(output.status.code(), Some(0));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("remove the JIT file"), "{stderr}");
    assert!(mock.server.requests()?.is_empty(), "the runner went on");
    Ok(())
}

#[tokio::test]
async fn run_cli_exits_1_and_deletes_the_session_when_the_job_cannot_be_acquired() -> Result<()> {
    let behavior = Behavior {
        acquire_failure: Some(200),
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;
    let started = start_runner(&mock, &scratch)?;

    let output = tokio::time::timeout(EXIT_BUDGET, started.child.wait_with_output())
        .await
        .context("the runner exited")??;

    assert_eq!(output.status.code(), Some(1));
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("acquire the job"), "{stderr}");
    let delete = mock.server.only_request("DELETE", "/broker/session")?;
    assert_eq!(delete.query("sessionId"), Some(SESSION_ID));
    Ok(())
}

async fn signal_shuts_the_job_down_as_failed(signal: Signal) -> Result<()> {
    let job = job_replacing("cancel", Some(("sleep 60", BACKGROUND_SLEEP)))?;
    let mock = MockGithub::start(job, Behavior::default()).await?;
    let scratch = Scratch::new()?;
    let started = start_runner(&mock, &scratch)?;
    let step_process = until("the step started", || {
        Ok(temp_file(&started.work_dir, "bg.pid")?.and_then(|path| pid_from(&path).ok()))
    })
    .await?;
    assert!(!started.jit_file.exists());

    let output = signal_and_wait(started, signal).await?;

    assert_eq!(
        output.status.code(),
        Some(0),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let complete = mock.complete_request()?;
    assert_eq!(complete["conclusion"], "failed");
    let conclusions: Vec<_> = complete["stepResults"]
        .as_array()
        .context("step results")?
        .iter()
        .map(|step| step["conclusion"].clone())
        .collect();
    assert_eq!(conclusions, ["canceled", "skipped"]);
    let delete = mock.server.only_request("DELETE", "/broker/session")?;
    assert_eq!(delete.query("sessionId"), Some(SESSION_ID));
    assert_gone(step_process)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_cli_sigterm_shuts_the_job_down_as_failed() -> Result<()> {
    signal_shuts_the_job_down_as_failed(Signal::TERM).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_cli_sigint_shuts_the_job_down_as_failed() -> Result<()> {
    signal_shuts_the_job_down_as_failed(Signal::INT).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn run_cli_sigterm_while_waiting_for_a_job_deletes_the_session() -> Result<()> {
    let behavior = Behavior {
        online: Online::Idle,
        ..Behavior::default()
    };
    let mock = MockGithub::start(fixture_job("hello", None)?, behavior).await?;
    let scratch = Scratch::new()?;
    let started = start_runner(&mock, &scratch)?;
    until("the first poll", || {
        Ok((mock.polls("Online")? > 0).then_some(()))
    })
    .await?;

    let output = signal_and_wait(started, Signal::TERM).await?;

    assert_eq!(output.status.code(), Some(0));
    let delete = mock.server.only_request("DELETE", "/broker/session")?;
    assert_eq!(delete.query("sessionId"), Some(SESSION_ID));
    assert!(mock.requests_to("POST", "/run/acquirejob")?.is_empty());
    Ok(())
}

#[test]
fn run_args_debug_output_does_not_show_the_jit_value() -> Result<()> {
    use clap::Parser;

    let cli = velnor_runner::cli::Cli::try_parse_from([
        "velnor-runner",
        "run",
        "--jit",
        "encoded-jit-secret-value",
    ])?;

    let shown = format!("{cli:?}");

    assert!(!shown.contains("encoded-jit-secret-value"), "{shown}");
    Ok(())
}
