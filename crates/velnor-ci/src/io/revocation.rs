// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::panic;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
use std::thread;
use std::time::{Duration, Instant};

use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::{Handle, Signals};

use crate::error::CiError;
use crate::github::GitHubWrite;

use super::fetch::REVOKE_PATH;

const SETTLE: Duration = Duration::from_secs(10);
const POLL: Duration = Duration::from_millis(10);

struct Shared<G> {
    token: Mutex<Option<Arc<G>>>,
    sending: Mutex<()>,
}

type Live<G> = Arc<Shared<G>>;

pub(super) struct Revocation<G: GitHubWrite + Send + Sync + 'static> {
    live: Live<G>,
    context: &'static str,
    cancellation: Option<Handle>,
}

impl<G: GitHubWrite + Send + Sync + 'static> Revocation<G> {
    pub(super) fn new(
        client: Option<Result<G, CiError>>,
        context: &'static str,
    ) -> Result<Self, CiError> {
        let client = client
            .transpose()
            .map_err(|error| error.context(context))?
            .map(Arc::new);
        let live: Live<G> = Arc::new(Shared {
            token: Mutex::new(client),
            sending: Mutex::new(()),
        });
        let cancellation = if lock(&live.token).is_some() {
            let hooked = Arc::clone(&live);
            let previous = panic::take_hook();
            panic::set_hook(Box::new(move |info| {
                previous(info);
                drop(send_within(&hooked, Duration::ZERO));
            }));
            Some(revoke_on_cancellation(&live).inspect_err(|_| drop_token(&live))?)
        } else {
            None
        };
        Ok(Self {
            live,
            context,
            cancellation,
        })
    }

    pub(super) fn client(&self) -> Option<Arc<G>> {
        lock(&self.live.token).clone()
    }

    pub(super) fn revoke(self) -> Result<(), CiError> {
        let sending = lock(&self.live.sending);
        match deliver(&self.live, &sending) {
            Some(outcome) => outcome.map_err(|e| e.context(self.context)),
            None => Ok(()),
        }
    }
}

impl<G: GitHubWrite + Send + Sync + 'static> Drop for Revocation<G> {
    fn drop(&mut self) {
        drop_token(&self.live);
        if let Some(cancellation) = &self.cancellation {
            cancellation.close();
        }
    }
}

fn revoke_on_cancellation<G: GitHubWrite + Send + Sync + 'static>(
    live: &Live<G>,
) -> Result<Handle, CiError> {
    let mut signals = Signals::new([SIGINT, SIGTERM])
        .map_err(|e| CiError::new(format!("cannot watch for SIGINT and SIGTERM: {e}")))?;
    let handle = signals.handle();
    let held = Arc::clone(live);
    thread::spawn(move || {
        if let Some(signal) = signals.forever().next() {
            drop(send_within(&held, SETTLE));
            std::process::exit(128 + signal);
        }
    });
    Ok(handle)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn acquire<T>(mutex: &Mutex<T>, patience: Duration) -> Option<MutexGuard<'_, T>> {
    let deadline = Instant::now() + patience;
    loop {
        match mutex.try_lock() {
            Ok(guard) => return Some(guard),
            Err(TryLockError::Poisoned(poisoned)) => return Some(poisoned.into_inner()),
            Err(TryLockError::WouldBlock) if Instant::now() < deadline => thread::sleep(POLL),
            Err(TryLockError::WouldBlock) => return None,
        }
    }
}

fn deliver<G: GitHubWrite>(
    live: &Shared<G>,
    _sending: &MutexGuard<'_, ()>,
) -> Option<Result<(), CiError>> {
    let client = lock(&live.token).take()?;
    Some(client.delete(REVOKE_PATH))
}

fn send_within<G: GitHubWrite>(
    live: &Shared<G>,
    patience: Duration,
) -> Option<Result<(), CiError>> {
    let sending = acquire(&live.sending, patience)?;
    deliver(live, &sending)
}

fn drop_token<G: GitHubWrite>(live: &Shared<G>) {
    let sending = lock(&live.sending);
    drop(deliver(live, &sending));
}

#[cfg(test)]
#[path = "revocation_tests.rs"]
mod tests;
