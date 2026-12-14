// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use tokio::sync::oneshot;
use velnor_runner_github::EncodedJit;

use super::admission::{Admission, JobExit};
use super::cleanup::{CleanupProof, ProofInputs, prove};
use super::readiness::HeldReport;
use super::{Event, Run, blocking};
use crate::error::{HostError, RustRunnerFailure};
use crate::launch_blocking::ListenFault;
use crate::readiness_scan::controller_config;
use crate::rust_runner::{GuestUser, ReservationId, RunningJob, census};

async fn supervise(
    reservation: ReservationId,
    mut job: RunningJob,
    stop: oneshot::Receiver<()>,
    max_runtime: Duration,
) -> Event {
    let binary = job.binary().to_owned();
    let exit = tokio::select! {
        status = job.wait() => if let Ok(status) = status {
            let exit = match job.breach(status).await {
                Some(breach) => JobExit::Breached(breach),
                None if !status.success() && job.started().await => JobExit::RanAndFailed(status),
                None => JobExit::Exited(status),
            };
            let diagnostics = job.diagnostics().await;
            if !diagnostics.is_empty() {
                eprintln!("rust_runner_job=output reservation={reservation} {diagnostics:?}");
            }
            exit
        } else {
            let _ = job.stop().await;
            JobExit::Stopped
        },
        _ = stop => {
            let _ = job.stop().await;
            JobExit::Stopped
        }
        () = tokio::time::sleep(max_runtime) => {
            let _ = job.stop().await;
            JobExit::TimedOut
        }
    };
    Event::Ended {
        reservation,
        exit,
        binary,
    }
}

impl Run<'_> {
    pub(super) fn runner_name(&self, connection: usize, reservation: ReservationId) -> String {
        let scale_set = self
            .connections
            .get(connection)
            .map_or("", |live| live.binding.scale_set.name());
        format!("{scale_set}-{reservation}")
    }

    pub(super) fn launch(
        &mut self,
        connection: usize,
        reservation: ReservationId,
        jit: EncodedJit,
    ) {
        if let Admission::Closed(reason) = self.admission() {
            eprintln!("rust-runner refused to launch reservation {reservation}: {reason:?}");
            drop(jit);
            self.begin_proof(reservation, JobExit::Stopped);
            return;
        }
        let Some(live) = self
            .connections
            .get(connection)
            .filter(|_| self.connection_open(connection))
        else {
            eprintln!(
                "rust-runner refused to launch reservation {reservation}: connection admission closed"
            );
            drop(jit);
            self.begin_proof(reservation, JobExit::Stopped);
            return;
        };
        let Some(facts) = self.slots.launching_facts(reservation) else {
            eprintln!("rust-runner has no trusted facts for reservation {reservation}");
            self.machine_ok = false;
            self.sync_launch_gate();
            self.begin_proof(reservation, JobExit::SpawnFailed);
            return;
        };
        let launcher = self.cx.launcher.clone();
        let guest = self.guest.clone();
        let gate = Arc::clone(&self.launch_open);
        let connection_gate = Arc::clone(&live.launch_open);
        let state = self.cx.state.clone();
        let config_sha256 = self.cx.config_sha256.clone();
        let binding = live.binding.clone();
        let drain = state.join("drain");
        let connection_drain = census::connection_marker(&state, binding.connection_id.as_str());
        let open = move || {
            let admitting = || {
                gate.load(Ordering::SeqCst)
                    && connection_gate.load(Ordering::SeqCst)
                    && census::marker_absent(&drain)
                    && census::marker_absent(&connection_drain)
            };
            admitting()
                && controller_config(&state).is_some_and(|(config, observed_sha256)| {
                    observed_sha256 == config_sha256
                        && config.connection(&binding.connection_id) == Some(&binding)
                })
                && admitting()
        };
        self.launches += 1;
        self.tasks.spawn(async move {
            let result = blocking(move || {
                if !open() || !launcher.refresh_runner_while(&open)? || !open() {
                    return Ok(None);
                }
                Ok(launcher.start_job_while(reservation, &jit, &facts, &guest, &open)?)
            })
            .await;
            Event::Started {
                reservation,
                result,
            }
        });
    }

    pub(super) fn sync_launch_gate(&self) {
        let open = matches!(self.admission(), Admission::Open { .. });
        self.launch_open.store(open, Ordering::SeqCst);
    }

    pub(super) fn on_started(
        &mut self,
        reservation: ReservationId,
        result: Result<Option<RunningJob>, ListenFault>,
    ) {
        self.launches = self.launches.saturating_sub(1);
        match result {
            Ok(Some(job)) => {
                let (stop, stopped) = oneshot::channel();
                if self.slots.start_running(reservation, stop) {
                    eprintln!("rust_runner_job=started reservation={reservation}");
                    let max_runtime = Duration::from_secs(self.config.host.max_job_runtime_secs);
                    self.tasks
                        .spawn(supervise(reservation, job, stopped, max_runtime));
                    if self.stopping {
                        self.slots.stop_all();
                    }
                } else {
                    let binary = job.binary().to_owned();
                    self.tasks.spawn(async move {
                        let _ = job.stop().await;
                        Event::Ended {
                            reservation,
                            exit: JobExit::Stopped,
                            binary,
                        }
                    });
                }
            }
            Ok(None) => {
                eprintln!(
                    "rust-runner refused to start reservation {reservation}: admission closed during the launch"
                );
                self.begin_proof(reservation, JobExit::Stopped);
            }
            Err(error) => {
                eprintln!("rust-runner start failed for reservation {reservation}: {error}");
                self.machine_ok = false;
                self.sync_launch_gate();
                self.begin_proof(reservation, JobExit::SpawnFailed);
            }
        }
    }

    pub(super) fn note_exit(&mut self, reservation: ReservationId, exit: &JobExit, binary: &str) {
        let healthy = match exit {
            JobExit::Exited(status) => status.success(),
            JobExit::RanAndFailed(_) => true,
            _ => return,
        };
        let fault = super::runner::RunnerFault {
            connection: self.exit_connection(reservation),
            reason: exit.describe(),
        };
        if let Some(failures) = self.runner.exited(healthy, binary, fault) {
            self.sync_launch_gate();
            eprintln!(
                "rust-runner closing admission after {failures} consecutive failed runner exits until the runner binary changes or the daemon restarts"
            );
        }
    }

    fn exit_connection(&self, reservation: ReservationId) -> Option<String> {
        let index = self.slots.connection_index(reservation)?;
        Some(
            self.connections
                .get(index)?
                .binding
                .connection_id
                .as_str()
                .to_owned(),
        )
    }

    pub(super) fn begin_proof(&mut self, reservation: ReservationId, exit: JobExit) {
        let described = exit.describe();
        if let Some(grant) = self.slots.begin_proof(reservation, exit) {
            eprintln!(
                "rust_runner_job=ended reservation={reservation} exit={described} {}",
                grant.describe()
            );
        }
        self.spawn_due_proofs();
    }

    pub(super) fn spawn_due_proofs(&mut self) {
        for (reservation, connection) in self.slots.claim_due_proofs() {
            let Some(live) = self.connections.get(connection) else {
                self.slots.proof_failed(reservation);
                continue;
            };
            let inputs = ProofInputs {
                launcher: self.cx.launcher.clone(),
                admin: live.admin.clone(),
                scale_set_id: live.scale_set_id,
                runner_name: self.runner_name(connection, reservation),
                reservation,
            };
            self.tasks.spawn(async move {
                let result = blocking(move || prove(&inputs)).await;
                Event::Proved {
                    reservation,
                    result,
                }
            });
        }
    }

    pub(super) fn on_proved(
        &mut self,
        reservation: ReservationId,
        result: Result<CleanupProof, ListenFault>,
    ) {
        match result {
            Ok(proof) => {
                if let Some(exit) = self.slots.release(proof) {
                    eprintln!(
                        "rust_runner_job=cleaned reservation={reservation} exit={}",
                        exit.describe()
                    );
                    self.publish_census();
                }
            }
            Err(error) => {
                if matches!(
                    error,
                    ListenFault::Host(HostError::RustRunner(RustRunnerFailure::JobDirsWedged))
                ) {
                    eprintln!(
                        "rust-runner quarantined reservation {reservation}: {error}; remove its work and stage directories in the velnor machine by hand, then restart the daemon"
                    );
                    self.slots.quarantine(reservation);
                } else {
                    eprintln!("rust-runner cleanup held for reservation {reservation}: {error}");
                    self.slots.proof_failed(reservation);
                }
            }
        }
    }

    pub(super) fn check_runner(&mut self) {
        if !self.runner.begin_check() {
            return;
        }
        let launcher = self.cx.launcher.clone();
        self.tasks.spawn(async move {
            let result =
                blocking(move || launcher.installed_runner_digest().map_err(Into::into)).await;
            Event::RunnerBinary(result)
        });
    }

    pub(super) fn check_machine(&mut self) {
        if self.machine_checking
            || (self.machine_ok && self.machine_probed.elapsed() < self.cx.launcher.machine_probe())
        {
            return;
        }
        self.machine_checking = true;
        let launcher = self.cx.launcher.clone();
        self.tasks.spawn(async move {
            let result = blocking(move || launcher.ensure_machine().map_err(Into::into)).await;
            Event::Machine(result)
        });
    }

    pub(super) fn on_machine(&mut self, result: Result<GuestUser, ListenFault>) {
        self.machine_checking = false;
        self.machine_probed = Instant::now();
        match result {
            Ok(guest) => {
                self.cx.release();
                self.guest = guest;
                self.machine_ok = true;
                self.sync_launch_gate();
            }
            Err(error) => {
                self.machine_ok = false;
                self.sync_launch_gate();
                eprintln!("rust-runner machine check held: {error}");
                self.cx
                    .hold(HeldReport::new("machine_check", None, &error.to_string()));
            }
        }
    }
}
