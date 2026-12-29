// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use velnor_runner_github::{Exchange, SessionRequest, Transport, TransportFail};

use crate::journal::{AssignmentKey, ConnectionJournal};
use crate::launch::steps::{ClaimedAcquire, run_claimed};
use crate::scale_set::EnsureError;

use super::TestResult;
use super::fixture::{REQUEST_ID, seed_one};
use super::rows::{assert_grant, assert_neighbor, authorization};

struct SharedAcquire {
    posts: Mutex<Vec<String>>,
    arrived: Mutex<mpsc::Sender<()>>,
    answer: Mutex<mpsc::Receiver<Vec<u8>>>,
}

struct Held {
    shared: Arc<SharedAcquire>,
    arrived: mpsc::Receiver<()>,
    answer: mpsc::Sender<Vec<u8>>,
}

struct HeldTransport {
    shared: Arc<SharedAcquire>,
}

impl Held {
    fn new() -> Self {
        let (arrived_tx, arrived) = mpsc::channel();
        let (answer, answer_rx) = mpsc::channel();
        Self {
            shared: Arc::new(SharedAcquire {
                posts: Mutex::new(Vec::new()),
                arrived: Mutex::new(arrived_tx),
                answer: Mutex::new(answer_rx),
            }),
            arrived,
            answer,
        }
    }

    fn posts(&self) -> TestResult<Vec<String>> {
        self.shared
            .posts
            .lock()
            .map(|posts| posts.clone())
            .map_err(|error| error.to_string().into())
    }

    fn deliver(&self, body: Vec<u8>) {
        let _sent = self.answer.send(body);
    }

    async fn wait(&self) -> TestResult<()> {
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

fn drive(
    scope: ConnectionJournal,
    shared: Arc<SharedAcquire>,
) -> TestResult<std::thread::JoinHandle<Result<(), String>>> {
    Ok(std::thread::Builder::new().spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        runtime.block_on(async move {
            let request = scope
                .assignment_identity(AssignmentKey::AssignedRequest {
                    request_id: REQUEST_ID,
                })
                .await
                .map_err(|error| error.to_string())?;
            let mut lane = HeldTransport { shared };
            match run_claimed(
                &mut lane,
                "queue-token",
                &scope,
                ClaimedAcquire::new(request),
                false,
            )
            .await
            {
                Ok(_) | Err(EnsureError::Uncertain) => Ok(()),
                Err(error) => Err(format!("{error:?}")),
            }
        })
    })?)
}

#[tokio::test(flavor = "multi_thread")]
async fn requested_acquire_overlapping_claims_post_once() -> TestResult<()> {
    let case = seed_one(false, Some(0)).await?;
    let held = Held::new();
    let first = drive(case.world.another_scope().await?, held.shared.clone())?;
    let second = drive(case.world.another_scope().await?, held.shared.clone())?;
    held.wait().await?;
    assert_eq!(held.posts()?, vec![format!("[{REQUEST_ID}]")]);
    let mut first = Some(first);
    let mut second = Some(second);
    let started = Instant::now();
    let (early, late) = loop {
        if first
            .as_ref()
            .is_some_and(std::thread::JoinHandle::is_finished)
        {
            break (
                first.take().ok_or("first claim")?,
                second.take().ok_or("second claim")?,
            );
        }
        if second
            .as_ref()
            .is_some_and(std::thread::JoinHandle::is_finished)
        {
            break (
                second.take().ok_or("second claim")?,
                first.take().ok_or("first claim")?,
            );
        }
        if started.elapsed() > Duration::from_secs(8) {
            return Err("both claims are still inside the acquire post".into());
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    };
    early.join().map_err(|error| format!("join: {error:?}"))??;
    let row = authorization(&case.world, REQUEST_ID).await?;
    assert_eq!(row.state, "requested");
    assert_eq!(row.fence, Some(1));
    assert!(row.json.is_none() && row.digest.is_none());
    held.deliver(format!(r#"{{"count":1,"value":[{REQUEST_ID}]}}"#).into_bytes());
    late.join().map_err(|error| format!("join: {error:?}"))??;
    assert_eq!(held.posts()?, vec![format!("[{REQUEST_ID}]")]);
    assert_grant(&case, REQUEST_ID).await?;
    assert_neighbor(&case.world).await?;
    Ok(())
}
