// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};
use rustix::fs::{FlockOperation, flock};
use rustix::io::Errno;

use super::super::mountinfo::device_of;

pub(in crate::sandbox) const TOOL_DEADLINE: Duration = Duration::from_secs(30);
pub(in crate::sandbox) const LOCK_WAIT: Duration = Duration::from_secs(90);
const KILL_GRACE: Duration = Duration::from_secs(5);
const POLL: Duration = Duration::from_millis(10);
const OUTPUT_KEPT: usize = 1 << 20;
const DIAGNOSTICS_KEPT: usize = 4096;

#[derive(Debug, thiserror::Error)]
pub(in crate::sandbox) enum NetError {
    #[error(
        "{command} did not finish within {seconds} s and was killed; stderr so far: {stderr:?}"
    )]
    ToolTimeout {
        command: String,
        seconds: f64,
        stderr: String,
    },
    #[error(
        "{command} did not finish within {seconds} s and did not exit {grace} s after it was killed; stderr so far: {stderr:?}"
    )]
    ToolStuck {
        command: String,
        seconds: f64,
        grace: f64,
        stderr: String,
    },
    #[error("{path} stayed locked by {holders} for {seconds} s")]
    LockTimeout {
        path: String,
        seconds: f64,
        holders: String,
    },
}

struct Output {
    bytes: Arc<Mutex<Vec<u8>>>,
    reader: std::thread::JoinHandle<()>,
}

fn drained(stream: Option<impl Read + Send + 'static>) -> Output {
    let bytes = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&bytes);
    let reader = std::thread::spawn(move || {
        let Some(mut stream) = stream else { return };
        let mut chunk = [0_u8; 8192];
        while let Ok(read) = stream.read(&mut chunk) {
            if read == 0 {
                break;
            }
            let mut kept = sink
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let room = OUTPUT_KEPT.saturating_sub(kept.len());
            kept.extend_from_slice(&chunk[..read.min(room)]);
        }
    });
    Output { bytes, reader }
}

impl Output {
    fn so_far(&self) -> String {
        let kept = self
            .bytes
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        String::from_utf8_lossy(&kept[..kept.len().min(DIAGNOSTICS_KEPT)])
            .trim()
            .to_owned()
    }

    fn finished(self) -> Vec<u8> {
        let _ = self.reader.join();
        std::mem::take(
            &mut *self
                .bytes
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        )
    }
}

pub(in crate::sandbox) fn reaped(child: &mut Child, within: Duration) -> bool {
    let limit = Instant::now() + within;
    loop {
        match child.try_wait() {
            Ok(None) if Instant::now() < limit => std::thread::sleep(POLL),
            Ok(None) => return false,
            Ok(Some(_)) | Err(_) => return true,
        }
    }
}

pub(in crate::sandbox) fn tool(program: &str, arguments: &[&str]) -> Result<String> {
    tool_within(program, arguments, TOOL_DEADLINE)
}

pub(in crate::sandbox) fn tool_within(
    program: &str,
    arguments: &[&str],
    deadline: Duration,
) -> Result<String> {
    tool_with_input(program, arguments, None, deadline)
}

pub(in crate::sandbox) fn tool_with_input(
    program: &str,
    arguments: &[&str],
    input: Option<&[u8]>,
    deadline: Duration,
) -> Result<String> {
    let command = format!("{program} {}", arguments.join(" "));
    let mut child = Command::new(program);
    child
        .args(arguments)
        .env_clear()
        .env("PATH", "/usr/sbin:/usr/bin:/sbin:/bin")
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child =
        crate::spawn_lock::run(|| child.spawn()).with_context(|| format!("run {program}"))?;
    let stdout = drained(child.stdout.take());
    let stderr = drained(child.stderr.take());
    if let (Some(input), Some(mut stdin)) = (input, child.stdin.take()) {
        stdin.write_all(input).ok();
    }
    let limit = Instant::now() + deadline;
    let status = loop {
        if let Some(status) = child
            .try_wait()
            .with_context(|| format!("wait for {program}"))?
        {
            break status;
        }
        if Instant::now() >= limit {
            let _ = child.kill();
            let (seconds, stderr) = (deadline.as_secs_f64(), stderr.so_far());
            let error = if reaped(&mut child, KILL_GRACE) {
                NetError::ToolTimeout {
                    command,
                    seconds,
                    stderr,
                }
            } else {
                NetError::ToolStuck {
                    command,
                    seconds,
                    grace: KILL_GRACE.as_secs_f64(),
                    stderr,
                }
            };
            return Err(error.into());
        }
        std::thread::sleep(POLL);
    };
    let stdout = stdout.finished();
    let stderr = stderr.finished();
    ensure!(
        status.success(),
        "{command} failed: {}",
        String::from_utf8_lossy(&stderr).trim()
    );
    Ok(String::from_utf8_lossy(&stdout).into_owned())
}

pub(in crate::sandbox) fn holding(locks: &str, device: (u32, u32), inode: u64) -> Vec<&str> {
    let identity = format!("{:02x}:{:02x}:{inode}", device.0, device.1);
    locks
        .lines()
        .filter(|line| !line.contains("->"))
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            (fields.get(5).copied()? == identity).then(|| fields.get(4).copied())?
        })
        .collect()
}

fn holders(path: &Path, lock: &File) -> String {
    let (Ok(metadata), Ok(locks), Ok(table)) = (
        lock.metadata(),
        std::fs::read_to_string("/proc/locks"),
        std::fs::read_to_string("/proc/self/mountinfo"),
    ) else {
        return "an unknown process".to_owned();
    };
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_owned());
    let Some(device) = device_of(&table, &resolved) else {
        return "an unknown process".to_owned();
    };
    let pids = holding(&locks, device, metadata.ino());
    if pids.is_empty() {
        "an unknown process".to_owned()
    } else {
        format!("pid {}", pids.join(", pid "))
    }
}

pub(in crate::sandbox) fn lock_within(path: &Path, wait: Duration) -> Result<File> {
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .with_context(|| format!("open {}; provision the machine first", path.display()))?;
    let limit = Instant::now() + wait;
    loop {
        match flock(&lock, FlockOperation::NonBlockingLockExclusive) {
            Ok(()) => return Ok(lock),
            Err(Errno::WOULDBLOCK) if Instant::now() < limit => std::thread::sleep(POLL),
            Err(Errno::WOULDBLOCK) => {
                return Err(NetError::LockTimeout {
                    path: path.display().to_string(),
                    seconds: wait.as_secs_f64(),
                    holders: holders(path, &lock),
                }
                .into());
            }
            Err(error) => return Err(error).context("lock the network slots"),
        }
    }
}
