// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;
use std::process::Stdio;

use super::job::DIAGNOSTICS_KEPT;
use super::machine::failure;
use super::{GUEST_RUNNER, ReservationId, RustRunnerLauncher, orb};
use crate::error::{HostError, RustRunnerFailure};

#[cfg(test)]
mod tests;

const WORK_DIR_PREFIX: &str = "--work-dir=";
const INIT_PID: u32 = 1;
const WEDGED_EXIT: i32 = 70;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineProcess {
    pub pid: u32,
    pub args: String,
}

impl MachineProcess {
    #[must_use]
    pub fn names_work_dir(&self, work_dir: &str) -> bool {
        names_work_dir(&self.args, work_dir)
    }

    #[must_use]
    pub fn is_runner(&self) -> bool {
        self.args
            .split_whitespace()
            .any(|token| token == GUEST_RUNNER)
    }
}

pub(crate) fn parse_ps(output: &str) -> Result<Vec<MachineProcess>, RustRunnerFailure> {
    let mut processes = Vec::new();
    for line in output.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let (pid, args) = line
            .split_once(char::is_whitespace)
            .map_or((line, ""), |(pid, args)| (pid, args.trim()));
        let pid = pid
            .parse::<u32>()
            .map_err(|_| RustRunnerFailure::ProcessList)?;
        processes.push(MachineProcess {
            pid,
            args: args.to_owned(),
        });
    }
    Ok(processes)
}

pub(crate) fn names_work_dir(args: &str, work_dir: &str) -> bool {
    args.split_whitespace().any(|token| {
        let path = token.strip_prefix(WORK_DIR_PREFIX).unwrap_or(token);
        path.strip_prefix(work_dir)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

const fn removal_verdict(code: Option<i32>) -> Result<(), RustRunnerFailure> {
    match code {
        Some(0) => Ok(()),
        Some(WEDGED_EXIT) => Err(RustRunnerFailure::JobDirsWedged),
        _ => Err(RustRunnerFailure::JobFilesLeft),
    }
}

fn survivors(listing: &str) -> Result<Vec<ReservationId>, HostError> {
    let numbers: Result<BTreeSet<u64>, HostError> = listing
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| {
            name.parse()
                .ok()
                .filter(|number| *number > 0)
                .ok_or_else(|| failure(RustRunnerFailure::JobDirsWedged))
        })
        .collect();
    Ok(numbers?
        .into_iter()
        .filter_map(ReservationId::new)
        .collect())
}

impl RustRunnerLauncher {
    pub(super) fn clean_job(&self, reservation: ReservationId) -> Result<(), HostError> {
        let mut command = self.guest()?;
        command
            .arg(GUEST_RUNNER)
            .args(["sandbox-cleanup", "--reservation"])
            .arg(reservation.to_string());
        let outcome = orb::run_keeping_stderr(command, self.budget(), true, Stdio::null());
        let stderr = match &outcome {
            Ok(finished) => &finished.stderr,
            Err(failed) => &failed.stderr,
        };
        let kept = &stderr[..stderr.len().min(DIAGNOSTICS_KEPT)];
        if !kept.is_empty() {
            eprintln!(
                "rust_runner_job=clean_output reservation={reservation} {:?}",
                String::from_utf8_lossy(kept)
            );
        }
        let finished = outcome.map_err(|failed| failure(failed.failure))?;
        removal_verdict(finished.status.code()).map_err(failure)
    }

    pub(super) fn clean_all_jobs(&self) -> Result<Vec<ReservationId>, HostError> {
        let mut command = self.guest()?;
        command.arg(GUEST_RUNNER).args(["sandbox-cleanup", "--all"]);
        let finished = orb::run(command, self.budget(), true).map_err(failure)?;
        removal_verdict(finished.status.code()).map_err(failure)?;
        survivors(&String::from_utf8_lossy(&finished.stdout))
    }

    pub fn list_processes(&self) -> Result<Vec<MachineProcess>, HostError> {
        let mut command = self.guest()?;
        command.args(["ps", "-eo", "pid=,args="]);
        let output = orb::run(command, self.budget(), true).map_err(HostError::RustRunner)?;
        if !output.status.success() {
            return Err(HostError::RustRunner(RustRunnerFailure::ProcessList));
        }
        let text = String::from_utf8(output.stdout)
            .map_err(|_| HostError::RustRunner(RustRunnerFailure::ProcessList))?;
        let processes = parse_ps(&text).map_err(HostError::RustRunner)?;
        if processes.iter().any(|process| process.pid == INIT_PID) {
            Ok(processes)
        } else {
            Err(HostError::RustRunner(RustRunnerFailure::ProcessList))
        }
    }

    pub fn kill_processes(&self, pids: &[u32]) -> Result<(), HostError> {
        if pids.is_empty() {
            return Ok(());
        }
        let mut command = self.guest()?;
        command
            .args(["kill", "-9"])
            .args(pids.iter().map(u32::to_string));
        let finished = orb::run(command, self.budget(), false).map_err(HostError::RustRunner)?;
        if finished.status.success() {
            Ok(())
        } else {
            Err(HostError::RustRunner(RustRunnerFailure::ProcessKill))
        }
    }
}
