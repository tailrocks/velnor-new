use std::io::Write;
use std::os::unix::process::CommandExt;
use std::process::{ExitStatus, Stdio};

use rustix::process::{Pid, Signal, kill_process_group};
use velnor_runner_github::EncodedJit;
use zeroize::Zeroizing;

use super::frames;
use super::machine::failure;
use super::{
    GUEST_RUNNER, GuestUser, JobPaths, ReservationId, RustRunnerLauncher, TrustedFacts,
    runner_binary,
};
use crate::error::{HostError, RustRunnerFailure};

#[must_use]
#[derive(Debug)]
pub struct RunningJob {
    child: tokio::process::Child,
    binary: String,
}

impl RustRunnerLauncher {
    pub fn start_job(
        &self,
        reservation: ReservationId,
        jit: &EncodedJit,
        facts: &TrustedFacts,
        user: &GuestUser,
    ) -> Result<RunningJob, HostError> {
        runner_binary::open(&self.runner_binary)?;
        let paths = JobPaths::of(reservation);
        let binary = self.installed_runner_digest()?;
        let frames = frames::encode(jit.expose(), &facts.to_file())
            .ok_or_else(|| failure(RustRunnerFailure::FrameDelivery))?;
        let child = self.spawn_sandbox(reservation, &paths, user, frames)?;
        Ok(RunningJob { child, binary })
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
        let mut command = self.guest();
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
