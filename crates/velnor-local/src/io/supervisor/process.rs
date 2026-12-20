// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io;

use nix::errno::Errno;
use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;
#[cfg(not(target_os = "linux"))]
use std::process::Stdio;
#[cfg(target_os = "linux")]
use tokio::fs;
#[cfg(not(target_os = "linux"))]
use tokio::process::Command;

fn pid_number(pid: &str) -> io::Result<i32> {
    match pid.parse::<i32>() {
        Ok(number) if number > 0 => Ok(number),
        _ => Err(io::Error::other(format!("invalid pid {pid}"))),
    }
}

pub(super) fn send(pid: &str, signal: Signal) -> io::Result<()> {
    let number = pid_number(pid)?;
    match kill(Pid::from_raw(number), signal) {
        Ok(()) | Err(Errno::ESRCH) => Ok(()),
        Err(error) => Err(io::Error::other(format!("kill {signal} {pid}: {error}"))),
    }
}

// Linux reads the kernel's record directly, so `down` needs no `ps` in a
// minimal image. Other platforms have no /proc and keep using `ps`.
#[cfg(target_os = "linux")]
pub(super) async fn command_of(pid: &str) -> io::Result<Option<String>> {
    let number = pid_number(pid)?;
    match fs::read(format!("/proc/{number}/cmdline")).await {
        Ok(bytes) => {
            let bytes = bytes.strip_suffix(&[0]).unwrap_or(&bytes);
            let args: Vec<_> = bytes
                .split(|byte| *byte == 0)
                .map(String::from_utf8_lossy)
                .collect();
            Ok(Some(args.join(" ")))
        }
        Err(error) if exited(&error) => Ok(None),
        Err(error) => Err(error),
    }
}

/// Whether reading a process's `/proc` record failed because the process is
/// gone: it has no entry, or it was reaped between the open and the read, which
/// the kernel reports as `ESRCH`.
#[cfg(target_os = "linux")]
fn exited(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound || error.raw_os_error() == Some(Errno::ESRCH as i32)
}

#[cfg(not(target_os = "linux"))]
pub(super) async fn command_of(pid: &str) -> io::Result<Option<String>> {
    let output = Command::new("ps")
        .args(["-p", pid, "-o", "command="])
        .stdin(Stdio::null())
        .output()
        .await?;
    if output.status.success() {
        let line = String::from_utf8_lossy(&output.stdout);
        return Ok(Some(line.trim().to_owned()));
    }
    if output.status.code() == Some(1) && output.stderr.is_empty() {
        return Ok(None);
    }
    let error = String::from_utf8_lossy(&output.stderr);
    Err(io::Error::other(format!(
        "ps -p {pid} -o command=: {}",
        error.trim()
    )))
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use std::io::Read;
    use std::process::Command;

    #[test]
    fn a_process_reaped_between_the_open_and_the_read_has_exited() {
        let mut child = Command::new("/usr/bin/sleep")
            .arg("60")
            .spawn()
            .unwrap_or_else(|e| unreachable!("{e}"));
        let mut record = std::fs::File::open(format!("/proc/{}/cmdline", child.id()))
            .unwrap_or_else(|e| unreachable!("{e}"));
        child.kill().unwrap_or_else(|e| unreachable!("{e}"));
        child.wait().unwrap_or_else(|e| unreachable!("{e}"));
        let Err(error) = record.read_to_end(&mut Vec::new()) else {
            unreachable!("the record of a reaped process was read");
        };
        assert!(super::exited(&error), "{error}");
    }
}
