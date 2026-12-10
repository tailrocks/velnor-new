// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod artifact;
mod cache;
mod checkout;
mod composite;
mod depth;
mod git;
mod mise;
mod mise_committed;
mod mise_lock;
mod mise_lock_urls;
mod mise_mbx;
mod mise_policy;
mod mise_registry;
mod umask;

pub(crate) use umask::Umask;

use std::sync::Arc;

use crate::broker::StoreWriter;
use crate::exec::{AdapterRegistry, ExecError};

fn reason(error: ExecError) -> String {
    match error {
        ExecError::Unsupported(text) => text,
        other => other.to_string(),
    }
}

pub(crate) fn registry(store: StoreWriter, umask: Umask) -> AdapterRegistry {
    let store = Arc::new(store);
    let mut registry = AdapterRegistry::empty();
    mise::register(&mut registry, &store);
    registry.register(Box::new(checkout::Checkout {
        store: store.clone(),
        lease: std::sync::Mutex::default(),
    }));
    registry.register(Box::new(cache::CacheAdapter::new(store, umask)));
    registry.register(Box::new(artifact::ArtifactAdapter));
    registry
}
