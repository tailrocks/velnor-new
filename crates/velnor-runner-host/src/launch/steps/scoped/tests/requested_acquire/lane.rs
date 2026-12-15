// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use velnor_runner_github::{Exchange, SessionRequest, Transport, TransportFail};

use crate::journal::{AssignedAcquireResult, ConnectionJournal, RequestedAcquireEvidence};
use crate::scale_set::EnsureError;

use super::super::TestResult;
use super::{Held, HeldTransport, SharedAcquire, Trace};

impl Default for Trace {
    fn default() -> Self {
        Self { posts: Vec::new() }
    }
}

impl Transport for Trace {
    fn exchange(&mut self, request: &SessionRequest) -> Result<Exchange, TransportFail> {
        let body = std::str::from_utf8(&request.body).map_err(|_| TransportFail::Reset)?;
        self.posts.push(body.to_owned());
        Err(TransportFail::Reset)
    }
}

impl Held {
    pub(super) fn new() -> TestResult<Self> {
        let (arrived_tx, arrived) = mpsc::channel();
        let (answer, answer_rx) = mpsc::channel();
        Ok(Self {
            shared: Arc::new(SharedAcquire {
                posts: Mutex::new(Vec::new()),
                arrived: Mutex::new(arrived_tx),
                answer: Mutex::new(answer_rx),
            }),
            arrived,
            answer,
        })
    }

    pub(super) fn posts(&self) -> TestResult<Vec<String>> {
        self.shared
            .posts
            .lock()
            .map(|posts| posts.clone())
            .map_err(|error| error.to_string().into())
    }

    pub(super) fn deliver(&self, body: Vec<u8>) {
        let _sent = self.answer.send(body);
    }

    pub(super) async fn wait(&self) -> TestResult<()> {
        let start = Instant::now();
        loop {
            match self.arrived.try_recv() {
                Ok(()) => return Ok(()),
                Err(mpsc::TryRecvError::Empty) if start.elapsed() < Duration::from_secs(8) => {
                    tokio::time::sleep(Duration::from_millis(20)).await;
                }
                Err(mpsc::TryRecvError::Empty) => return Err("acquire post did not arrive".into()),
                Err(mpsc::TryRecvError::Disconnected) => {
                    return Err("acquire worker stopped before the post".into());
                }
            }
        }
    }
}

impl Transport for HeldTransport {
    fn exchange(&mut self, request: &SessionRequest) -> Result<Exchange, TransportFail> {
        let body = std::str::from_utf8(&request.body).map_err(|_| TransportFail::Reset)?;
        self.shared
            .posts
            .lock()
            .map_err(|_| TransportFail::Reset)?
            .push(body.to_owned());
        let _signaled = self
            .shared
            .arrived
            .lock()
            .map_err(|_| TransportFail::Reset)?
            .send(());
        let bytes = self
            .shared
            .answer
            .lock()
            .map_err(|_| TransportFail::Reset)?
            .recv_timeout(Duration::from_secs(8))
            .map_err(|_| TransportFail::Reset)?;
        Ok(Exchange {
            status: 200,
            body: bytes,
        })
    }
}

pub(super) async fn resume<T>(
    scope: &ConnectionJournal,
    lane: &mut T,
    token: &str,
) -> TestResult<()>
where
    T: Transport + ?Sized,
{
    for item in scope.requested_acquire_evidence().await? {
        match item {
            RequestedAcquireEvidence::Unknown => {}
            RequestedAcquireEvidence::Unsent {
                request,
                already_assigned: true,
                ..
            } => {
                let request_id = request.request_id().ok_or("request")?;
                scope
                    .record_request_acquire(
                        &request,
                        AssignedAcquireResult::Returned(vec![request_id]),
                    )
                    .await?;
            }
            RequestedAcquireEvidence::Unsent {
                request,
                already_assigned: false,
                ..
            } => match super::super::super::run_claimed(
                lane,
                token,
                scope,
                super::super::super::ClaimedAcquire::new(request),
                false,
            )
            .await
            {
                Ok(_) | Err(EnsureError::Uncertain) => {}
                Err(error) => return Err(format!("resume: {error:?}").into()),
            },
        }
    }
    Ok(())
}

pub(super) fn drive(
    scope: ConnectionJournal,
    shared: Arc<SharedAcquire>,
) -> TestResult<std::thread::JoinHandle<Result<(), String>>> {
    let token = "queue-token".to_owned();
    Ok(std::thread::Builder::new().spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let mut lane = HeldTransport { shared };
        runtime
            .block_on(resume(&scope, &mut lane, &token))
            .map_err(|error| error.to_string())
    })?)
}
