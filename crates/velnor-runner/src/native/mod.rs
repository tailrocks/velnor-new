// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod artifact;
mod cache;
mod checkout;
mod checkout_pin;
mod depth;
mod git;
mod mise;
mod mise_committed;
mod mise_exec;
mod mise_lock;
mod mise_lock_urls;
mod mise_mbx;
mod mise_policy;
mod mise_registry;
mod setup_velnor;
mod umask;

#[cfg(any(test, feature = "test-support"))]
pub(crate) use mise::identity::test_tools_identity;
pub(crate) use mise::identity::trusted_tools_identity;
pub(crate) use mise_exec::{MiseExecArgs, run as run_mise_exec};
pub(crate) use umask::Umask;

use std::sync::Arc;

use crate::broker::StoreWriter;
use crate::exec::{AdapterRegistry, ExecError};

pub(crate) fn escape(text: &str) -> String {
    text.replace('%', "%25")
        .replace('\r', "%0D")
        .replace('\n', "%0A")
}

pub(crate) fn names_action(name: &str, action: &str) -> bool {
    let split = |value: &str| {
        let mut parts = value.splitn(3, '/');
        let owner = parts.next()?;
        let repository = parts.next()?;
        Some((
            owner.to_owned(),
            repository.to_owned(),
            parts.next().map(str::to_owned),
        ))
    };
    match (split(name), split(action)) {
        (Some((owner, repository, path)), Some((want_owner, want_repository, want_path))) => {
            owner.eq_ignore_ascii_case(&want_owner)
                && repository.eq_ignore_ascii_case(&want_repository)
                && path == want_path
        }
        _ => false,
    }
}

pub(crate) fn names_repository(reference: &str, repository: &str) -> bool {
    reference
        .split_once('@')
        .is_some_and(|(name, _)| names_action(name, repository))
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
    registry.register(Box::new(cache::CacheAdapter::restore(store.clone(), umask)));
    registry.register(Box::new(cache::CacheAdapter::save(store, umask)));
    registry.register(Box::new(artifact::ArtifactAdapter::upload()));
    registry.register(Box::new(artifact::ArtifactAdapter::download()));
    registry
}

#[cfg(test)]
mod tests {
    use super::names_repository;

    #[test]
    fn names_repository_matches_the_action_subdirectory_exactly() {
        assert!(names_repository(
            "actions/cache/restore@v5",
            "actions/cache/restore"
        ));
        assert!(names_repository(
            "ACTIONS/Cache/restore@v5",
            "actions/cache/restore"
        ));
        assert!(!names_repository(
            "actions/cache/RESTORE@v5",
            "actions/cache/restore"
        ));
        assert!(!names_repository(
            "tailrocks/velnor-new/Actions/setup-velnor@abc",
            "tailrocks/velnor-new/actions/setup-velnor"
        ));
    }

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
