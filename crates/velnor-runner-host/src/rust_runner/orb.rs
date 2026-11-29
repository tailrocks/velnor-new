// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Read as _;
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::error::RustRunnerFailure;

const POLL: Duration = Duration::from_millis(10);
const CAPTURE_LIMIT: u64 = 8 * 1024 * 1024;
const SALVAGE: Duration = Duration::from_millis(500);

pub(super) struct Finished {
    pub(super) status: ExitStatus,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
}

struct Taken {
    bytes: Vec<u8>,
    whole: bool,
}

type Captured = Receiver<Taken>;

pub(super) struct Failed {
    pub(super) failure: RustRunnerFailure,
    pub(super) stderr: Vec<u8>,
}

pub(super) fn run(
    command: Command,
    deadline: Duration,
    capture: bool,
) -> Result<Finished, RustRunnerFailure> {
    run_with_stdin(command, deadline, capture, Stdio::null())
}

pub(super) fn run_with_stdin(
    command: Command,
    deadline: Duration,
    capture: bool,
    stdin: Stdio,
) -> Result<Finished, RustRunnerFailure> {
    run_keeping_stderr(command, deadline, capture, stdin).map_err(|failed| failed.failure)
}

pub(super) fn run_keeping_stderr(
    mut command: Command,
    deadline: Duration,
    capture: bool,
    stdin: Stdio,
) -> Result<Finished, Failed> {
    command
        .stdin(stdin)
        .stdout(if capture {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stderr(if capture {
            Stdio::piped()
        } else {
            Stdio::inherit()
        })
        .process_group(0);
    let mut child = command.spawn().map_err(|_| Failed {
        failure: RustRunnerFailure::OrbUnavailable,
        stderr: Vec::new(),
    })?;
    let limit = Instant::now() + deadline;
    let group = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
    let stdout = child.stdout.take().map(capture_of);
    let stderr = child.stderr.take().map(capture_of);
    let status = match wait_until(&mut child, group, limit) {
        Ok(status) => status,
        Err(failure) => {
            return Err(Failed {
                failure,
                stderr: salvaged(stderr),
            });
        }
    };
    kill_group(group);
    let out = match collected(stdout, group, limit) {
        Ok(read) => read,
        Err(failure) => {
            return Err(Failed {
                failure,
                stderr: salvaged(stderr),
            });
        }
    };
    let err = match collected(stderr, group, limit) {
        Ok(read) => read,
        Err(failure) => {
            return Err(Failed {
                failure,
                stderr: Vec::new(),
            });
        }
    };
    if out.whole && err.whole {
        return Ok(Finished {
            status,
            stdout: out.bytes,
            stderr: err.bytes,
        });
    }
    Err(Failed {
        failure: RustRunnerFailure::OrbOutputTooLarge,
        stderr: err.bytes,
    })
}

fn capture_of(stream: impl std::io::Read + Send + 'static) -> Captured {
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(read_bounded(stream));
    });
    receiver
}

fn wait_until(
    child: &mut Child,
    group: Option<Pid>,
    limit: Instant,
) -> Result<ExitStatus, RustRunnerFailure> {
    loop {
        match child.try_wait() {
            Ok(Some(status)) => return Ok(status),
            Ok(None) if Instant::now() < limit => std::thread::sleep(POLL),
            Ok(None) | Err(_) => {
                kill_group(group);
                let _ = child.kill();
                let _ = child.wait();
                return Err(RustRunnerFailure::OrbTimeout);
            }
        }
    }
}

fn kill_group(group: Option<Pid>) {
    if let Some(group) = group {
        let _ = kill_process_group(group, Signal::KILL);
    }
}

fn read_bounded(stream: impl std::io::Read) -> Taken {
    let mut bytes = Vec::new();
    let mut bounded = stream.take(CAPTURE_LIMIT + 1);
    let _ = bounded.read_to_end(&mut bytes);
    let whole = u64::try_from(bytes.len()).is_ok_and(|read| read <= CAPTURE_LIMIT);
    Taken { bytes, whole }
}

fn salvaged(reader: Option<Captured>) -> Vec<u8> {
    reader
        .and_then(|reader| reader.recv_timeout(SALVAGE).ok())
        .map_or_else(Vec::new, |read| read.bytes)
}

fn collected(
    reader: Option<Captured>,
    group: Option<Pid>,
    limit: Instant,
) -> Result<Taken, RustRunnerFailure> {
    let Some(reader) = reader else {
        return Ok(Taken {
            bytes: Vec::new(),
            whole: true,
        });
    };
    reader
        .recv_timeout(limit.saturating_duration_since(Instant::now()))
        .map_err(|_| {
            kill_group(group);
            RustRunnerFailure::OrbTimeout
        })
}
