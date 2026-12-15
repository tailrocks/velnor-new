// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::error::RustRunnerFailure;

const POLL: Duration = Duration::from_millis(10);
const KEPT: usize = 8 * 1024 * 1024;
const SALVAGE: Duration = Duration::from_millis(500);

pub(super) struct Finished {
    pub(super) status: ExitStatus,
    pub(super) stdout: Vec<u8>,
    pub(super) stderr: Vec<u8>,
}

struct State {
    bytes: Vec<u8>,
    ended: bool,
}

struct Taken {
    bytes: Vec<u8>,
    ended: bool,
}

type Shared = Arc<(Mutex<State>, Condvar)>;

struct Capture(Shared);

pub(super) struct Failed {
    pub(super) failure: RustRunnerFailure,
    pub(super) stderr: Vec<u8>,
}

fn locked(state: &Mutex<State>) -> MutexGuard<'_, State> {
    state
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

impl Capture {
    fn of(stream: impl std::io::Read + Send + 'static) -> Self {
        let shared: Shared = Arc::new((
            Mutex::new(State {
                bytes: Vec::new(),
                ended: false,
            }),
            Condvar::new(),
        ));
        let sink = Arc::clone(&shared);
        std::thread::spawn(move || {
            let mut stream = stream;
            let mut chunk = vec![0_u8; 8192];
            while let Ok(read) = stream.read(&mut chunk) {
                if read == 0 {
                    break;
                }
                let mut state = locked(&sink.0);
                let room = (KEPT + 1).saturating_sub(state.bytes.len());
                state.bytes.extend_from_slice(&chunk[..read.min(room)]);
                if state.bytes.len() > KEPT {
                    break;
                }
            }
            locked(&sink.0).ended = true;
            sink.1.notify_all();
        });
        Self(shared)
    }

    fn until(&self, limit: Instant) -> Taken {
        let mut state = locked(&self.0.0);
        while !state.ended {
            let left = limit.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self
                .0
                .1
                .wait_timeout(state, left)
                .map_or_else(|error| error.into_inner().0, |(state, _)| state);
        }
        Taken {
            bytes: state.bytes.clone(),
            ended: state.ended,
        }
    }
}

fn settled(capture: Option<&Capture>, limit: Instant) -> Taken {
    capture.map_or_else(
        || Taken {
            bytes: Vec::new(),
            ended: true,
        },
        |capture| capture.until(limit),
    )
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
    let stdout = child.stdout.take().map(Capture::of);
    let stderr = child.stderr.take().map(Capture::of);
    let status = match wait_until(&mut child, group, limit) {
        Ok(status) => status,
        Err(failure) => {
            return Err(Failed {
                failure,
                stderr: settled(stderr.as_ref(), Instant::now() + SALVAGE).bytes,
            });
        }
    };
    kill_group(group);
    let out = settled(stdout.as_ref(), limit);
    let err = settled(stderr.as_ref(), limit);
    if !out.ended || !err.ended {
        kill_group(group);
        return Err(Failed {
            failure: RustRunnerFailure::OrbTimeout,
            stderr: err.bytes,
        });
    }
    if out.bytes.len() > KEPT || err.bytes.len() > KEPT {
        return Err(Failed {
            failure: RustRunnerFailure::OrbOutputTooLarge,
            stderr: err.bytes,
        });
    }
    Ok(Finished {
        status,
        stdout: out.bytes,
        stderr: err.bytes,
    })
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

pub(super) fn run_guest_complete(
    command: Command,
    deadline: Duration,
) -> Result<Finished, RustRunnerFailure> {
    let mut finished = run(command, deadline, true)?;
    let (stdout, status) = split_sentinel(&finished.stdout)?;
    finished.stdout.truncate(stdout);
    finished.status = ExitStatus::from_raw(i32::from(status) << 8);
    Ok(finished)
}

fn split_sentinel(output: &[u8]) -> Result<(usize, u8), RustRunnerFailure> {
    const MARKER: &[u8] = b"\nvelnor-orb-end ";
    let found = |haystack: &[u8]| {
        haystack
            .windows(MARKER.len())
            .rposition(|part| part == MARKER)
    };
    let at = found(output).ok_or(RustRunnerFailure::OrbOutputIncomplete)?;
    let status = output[at + MARKER.len()..]
        .strip_suffix(b"\n")
        .filter(|digits| {
            digits.iter().all(u8::is_ascii_digit)
                && (digits == b"0" || digits.first() != Some(&b'0'))
        })
        .and_then(|digits| std::str::from_utf8(digits).ok()?.parse::<u8>().ok());
    let body = &output[..at];
    match status {
        Some(status) if found(body).is_none() && !body.starts_with(&MARKER[1..]) => {
            Ok((at, status))
        }
        _ => Err(RustRunnerFailure::OrbOutputIncomplete),
    }
}

#[cfg(test)]
mod sentinel_tests;
#[cfg(test)]
mod shell_tests;
