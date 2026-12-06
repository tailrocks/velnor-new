// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::panic;
use std::sync::{Arc, Mutex, PoisonError};

use crate::error::CiError;
use crate::github::GitHubWrite;

use super::fetch::REVOKE_PATH;

type Live<G> = Arc<Mutex<Option<Arc<G>>>>;

pub(super) struct Revocation<G: GitHubWrite + Send + Sync + 'static> {
    live: Live<G>,
    refused: Option<CiError>,
    context: &'static str,
}

impl<G: GitHubWrite + Send + Sync + 'static> Revocation<G> {
    pub(super) fn new(client: Option<Result<G, CiError>>, context: &'static str) -> Self {
        let (client, refused) = match client {
            None => (None, None),
            Some(Ok(client)) => (Some(Arc::new(client)), None),
            Some(Err(error)) => (None, Some(error)),
        };
        let live: Live<G> = Arc::new(Mutex::new(client));
        if lock(&live).is_some() {
            let hooked = Arc::clone(&live);
            let previous = panic::take_hook();
            panic::set_hook(Box::new(move |info| {
                previous(info);
                drop_token(&hooked);
            }));
        }
        Self {
            live,
            refused,
            context,
        }
    }

    pub(super) fn client(&self) -> Option<Arc<G>> {
        lock(&self.live).clone()
    }

    pub(super) fn revoke(mut self) -> Result<(), CiError> {
        if let Some(error) = self.refused.take() {
            return Err(error.context(self.context));
        }
        match lock(&self.live).take() {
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
    }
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
