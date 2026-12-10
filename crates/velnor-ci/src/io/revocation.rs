// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::panic;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread;

use signal_hook::consts::{SIGINT, SIGTERM};
use signal_hook::iterator::{Handle, Signals};

use crate::error::CiError;
use crate::github::GitHubWrite;

use super::fetch::REVOKE_PATH;

type Live<G> = Arc<Mutex<Option<Arc<G>>>>;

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
        let live: Live<G> = Arc::new(Mutex::new(client));
        let cancellation = if lock(&live).is_some() {
            let hooked = Arc::clone(&live);
            let previous = panic::take_hook();
            panic::set_hook(Box::new(move |info| {
                previous(info);
                drop_token(&hooked);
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
        lock(&self.live).clone()
    }

    pub(super) fn revoke(self) -> Result<(), CiError> {
        let taken = lock(&self.live).take();
        match taken {
            Some(client) => client
                .delete(REVOKE_PATH)
                .map_err(|e| e.context(self.context)),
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
            drop_token(&held);
            std::process::exit(128 + signal);
        }
    });
    Ok(handle)
}

fn lock<G>(live: &Live<G>) -> std::sync::MutexGuard<'_, Option<Arc<G>>> {
    live.lock().unwrap_or_else(PoisonError::into_inner)
}

fn drop_token<G: GitHubWrite>(live: &Live<G>) {
    let client = lock(live).take();
    if let Some(client) = client {
        let _ = client.delete(REVOKE_PATH);
    }
}

#[cfg(test)]
#[path = "revocation_tests.rs"]
mod tests;
