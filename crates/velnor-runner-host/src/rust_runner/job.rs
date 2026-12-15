use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::{ExitStatus, Stdio};

use rustix::process::{Pid, Signal, kill_process_group};
use velnor_runner_github::EncodedJit;
use zeroize::Zeroizing;

use super::frames;
use super::machine::failure;
use super::{
    GUEST_RUNNER, GuestUser, JobPaths, ReservationId, RustRunnerLauncher, TrustedFacts, orb,
};
use crate::error::{HostError, RustRunnerFailure};

#[cfg(test)]
mod tests;

const BREACH_EXIT: i32 = 125;
pub(super) const DIAGNOSTICS_KEPT: usize = 64 * 1024;
const DIAGNOSTICS_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

async fn kept(mut stream: tokio::process::ChildStderr) -> Vec<u8> {
    use tokio::io::AsyncReadExt;

    let mut bytes = Vec::new();
    let mut chunk = vec![0_u8; 8192];
    while let Ok(read) = stream.read(&mut chunk).await {
        if read == 0 {
            break;
        }
        let room = DIAGNOSTICS_KEPT - bytes.len();
        bytes.extend_from_slice(&chunk[..read.min(room)]);
    }
    bytes
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum JobBreach {
    Disk,
    ForeignDevice,
    MachineFull,
    Processes,
    Memory,
    Killed,
}

#[derive(serde::Deserialize)]
struct BreachRecord {
    breach: JobBreach,
}

#[derive(serde::Deserialize)]
struct StartedRecord {
    started: bool,
}

#[must_use]
#[derive(Debug)]
pub struct RunningJob {
    child: tokio::process::Child,
    stderr: Option<tokio::task::JoinHandle<Vec<u8>>>,
    binary: String,
    launcher: RustRunnerLauncher,
    reservation: ReservationId,
}

impl RustRunnerLauncher {
    pub fn start_job(
        &self,
        reservation: ReservationId,
        jit: &EncodedJit,
        facts: &TrustedFacts,
        user: &GuestUser,
    ) -> Result<RunningJob, HostError> {
        self.start_job_while(reservation, jit, facts, user, &|| true)?
            .ok_or_else(|| failure(RustRunnerFailure::Spawn))
    }

    pub(in crate::rust_runner) fn start_job_while(
        &self,
        reservation: ReservationId,
        jit: &EncodedJit,
        facts: &TrustedFacts,
        user: &GuestUser,
        open: &dyn Fn() -> bool,
    ) -> Result<Option<RunningJob>, HostError> {
        let verified = self.runner_digest()?;
        let paths = JobPaths::of(reservation);
        let binary = self.installed_runner_digest()?;
        if binary != verified {
            return Err(failure(RustRunnerFailure::BinaryCopy));
        }
        let frames = frames::encode(jit.expose(), &facts.to_file())
            .ok_or_else(|| failure(RustRunnerFailure::FrameDelivery))?;
        if !open() {
            return Ok(None);
        }
        let mut child = self.spawn_sandbox(reservation, &paths, user, frames)?;
        let stderr = child.stderr.take().map(|stream| tokio::spawn(kept(stream)));
        Ok(Some(RunningJob {
            child,
            stderr,
            binary,
            launcher: self.clone(),
            reservation,
        }))
    }

    fn spawn_sandbox(
        &self,
        reservation: ReservationId,
        paths: &JobPaths,
        user: &GuestUser,
        frames: Zeroizing<Vec<u8>>,
    ) -> Result<tokio::process::Child, HostError> {
        let (reader, mut writer) =
            std::io::pipe().map_err(|_| failure(RustRunnerFailure::FrameDelivery))?;
        std::thread::Builder::new()
            .spawn(move || {
                let _ = writer.write_all(&frames);
            })
            .map_err(|_| failure(RustRunnerFailure::FrameDelivery))?;
        let mut command = self.guest()?;
        command
            .arg(GUEST_RUNNER)
            .args(["sandbox", "--profile", "job", "--reservation"])
            .arg(reservation.to_string())
            .args(["--uid", &user.uid().to_string()])
            .args(["--gid", &user.gid().to_string()])
            .args(["--home", user.home()])
            .args(["--work-dir", paths.guest_work_dir()])
            .args(["--disk-limit-gib", &self.job_limit_gib.to_string()])
            .args(["--max-jobs", &self.max_jobs.to_string()])
            .arg("--stdin-frames")
            .args(["--", GUEST_RUNNER, "run", "--jit", "-"])
            .args(["--work-dir", JobPaths::job_work_dir()])
            .stdin(Stdio::from(reader))
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .process_group(0);
        tokio::process::Command::from(command)
            .kill_on_drop(true)
            .spawn()
            .map_err(|_| failure(RustRunnerFailure::Spawn))
    }
}

impl RunningJob {
    #[must_use]
    pub fn binary(&self) -> &str {
        &self.binary
    }

    pub async fn wait(&mut self) -> Result<ExitStatus, HostError> {
        let status = self.child.wait().await;
        status.map_err(|_| failure(RustRunnerFailure::Wait))
    }

    pub(crate) async fn breach(&self, status: ExitStatus) -> Option<JobBreach> {
        if status.code() != Some(BREACH_EXIT) {
            return None;
        }
        let launcher = self.launcher.clone();
        let reservation = self.reservation;
        tokio::task::spawn_blocking(move || launcher.read_breach(reservation))
            .await
            .ok()
            .flatten()
    }

    pub(crate) async fn started(&self) -> bool {
        let launcher = self.launcher.clone();
        let reservation = self.reservation;
        tokio::task::spawn_blocking(move || launcher.read_started(reservation))
            .await
            .unwrap_or(true)
    }

    pub(crate) async fn diagnostics(&mut self) -> String {
        let Some(handle) = self.stderr.take() else {
            return String::new();
        };
        match tokio::time::timeout(DIAGNOSTICS_WAIT, handle).await {
            Ok(Ok(bytes)) => String::from_utf8_lossy(&bytes).into_owned(),
            _ => String::new(),
        }
    }

    pub async fn stop(mut self) -> Result<(), HostError> {
        if let Some(pid) = self.child.id().and_then(|id| i32::try_from(id).ok())
            && let Some(group) = Pid::from_raw(pid)
        {
            let _ = kill_process_group(group, Signal::KILL);
        }
        let reaped = self.child.wait().await;
        reaped
            .map(drop)
            .map_err(|_| failure(RustRunnerFailure::Wait))
    }
}

fn started_from(read: Result<Option<Vec<u8>>, RustRunnerFailure>) -> bool {
    match read {
        Ok(None) => false,
        Ok(Some(record)) => {
            serde_json::from_slice::<StartedRecord>(&record).map_or(true, |record| record.started)
        }
        Err(_) => true,
    }
}

impl RustRunnerLauncher {
    fn read_record(&self, guest_file: &str) -> Result<Option<Vec<u8>>, RustRunnerFailure> {
        let command = self
            .guest_complete(&["/usr/bin/cat", guest_file])
            .map_err(|_| RustRunnerFailure::OrbUnsafe)?;
        let finished = orb::run_guest_complete(command, self.budget())?;
        Ok(finished.status.success().then_some(finished.stdout))
    }

    fn read_breach(&self, reservation: ReservationId) -> Option<JobBreach> {
        let record = self
            .read_record(JobPaths::of(reservation).guest_breach_file())
            .ok()??;
        serde_json::from_slice::<BreachRecord>(&record)
            .ok()
            .map(|record| record.breach)
    }

    fn read_started(&self, reservation: ReservationId) -> bool {
        started_from(self.read_record(JobPaths::of(reservation).guest_started_file()))
    }
}
