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

pub(crate) fn names_repository(reference: &str, repository: &str) -> bool {
    reference
        .split_once('@')
        .is_some_and(|(name, _)| name.eq_ignore_ascii_case(repository))
}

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

#[cfg(test)]
mod tests {
    use super::names_repository;

    #[test]
    fn names_repository_ignores_the_case_of_the_repository_only() {
        assert!(names_repository("actions/checkout@v7", "actions/checkout"));
        assert!(names_repository("ACTIONS/CHECKOUT@v7", "actions/checkout"));
        assert!(!names_repository(
            "actions/checkout-extra@v1",
            "actions/checkout"
        ));
        assert!(!names_repository("actions/checkout", "actions/checkout"));
        assert!(names_repository("actions/checkout@V7", "actions/checkout"));
    }
}
