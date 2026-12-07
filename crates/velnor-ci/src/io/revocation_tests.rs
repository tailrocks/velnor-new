// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::panic::{self, AssertUnwindSafe};
use std::sync::{Mutex, mpsc};
use std::thread;
use std::time::Duration;

use super::*;
use crate::github::GitHub;

#[derive(Default)]
struct Recorder {
    deleted: Mutex<Vec<String>>,
    panics: bool,
}

impl GitHub for Arc<Recorder> {
    fn get(&self, _path: &str) -> Result<String, CiError> {
        Err(CiError::new("unused"))
    }
}

impl GitHubWrite for Arc<Recorder> {
    fn wait(&self, _duration: Duration) {}

    fn upload(&self, _url: &str, _bytes: &[u8]) -> Result<String, CiError> {
        Err(CiError::new("unused"))
    }

    fn patch(&self, _path: &str, _json: &str) -> Result<String, CiError> {
        Err(CiError::new("unused"))
    }

    fn delete(&self, path: &str) -> Result<(), CiError> {
        self.deleted
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(path.to_owned());
        if self.panics {
            panic::panic_any("the delete panicked");
        }
        Ok(())
    }
}

fn deleted(recorder: &Recorder) -> Vec<String> {
    recorder
        .deleted
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

fn armed(recorder: &Arc<Recorder>) -> Revocation<Arc<Recorder>> {
    Revocation::new(Some(Ok(Arc::clone(recorder))), "context")
        .unwrap_or_else(|error| unreachable!("{error}"))
}

#[test]
fn an_explicit_revoke_deletes_the_token_once_and_the_drop_adds_nothing() {
    let recorder = Arc::new(Recorder::default());
    assert_eq!(armed(&recorder).revoke(), Ok(()));
    assert_eq!(deleted(&recorder), [REVOKE_PATH]);
}

#[test]
fn a_return_that_skips_the_explicit_revoke_still_deletes_the_token() {
    let recorder = Arc::new(Recorder::default());
    drop(armed(&recorder));
    assert_eq!(deleted(&recorder), [REVOKE_PATH]);
}

#[test]
fn an_unwinding_panic_deletes_the_token_once() {
    let recorder = Arc::new(Recorder::default());
    let outcome = panic::catch_unwind(AssertUnwindSafe(|| {
        let _guard = armed(&recorder);
        panic::panic_any("the fetch panicked");
    }));
    assert!(outcome.is_err());
    assert_eq!(deleted(&recorder), [REVOKE_PATH]);
}

#[test]
fn a_panic_inside_the_delete_of_an_explicit_revoke_does_not_deadlock_and_deletes_once() {
    let recorder = Arc::new(Recorder {
        panics: true,
        ..Recorder::default()
    });
    let (done, finished) = mpsc::channel();
    let worker = Arc::clone(&recorder);
    thread::spawn(move || {
        let outcome = panic::catch_unwind(AssertUnwindSafe(|| armed(&worker).revoke()));
        let _ = done.send(outcome.is_err());
    });
    if finished.recv_timeout(Duration::from_secs(20)) != Ok(true) {
        eprintln!("the revoke deadlocked or did not panic");
        std::process::abort();
    }
    assert_eq!(deleted(&recorder), [REVOKE_PATH]);
}

#[test]
fn a_run_without_a_token_deletes_nothing_and_revokes_cleanly() {
    let revocation: Revocation<Arc<Recorder>> =
        Revocation::new(None, "context").unwrap_or_else(|error| unreachable!("{error}"));
    assert!(revocation.client().is_none());
    assert_eq!(revocation.revoke(), Ok(()));
}

#[test]
fn a_client_that_could_not_be_built_refuses_the_run_before_any_token_use() {
    let refused = Revocation::<Arc<Recorder>>::new(Some(Err(CiError::new("no api"))), "context");
    assert_eq!(
        refused.err(),
        Some(CiError::new("no api").context("context"))
    );
}
