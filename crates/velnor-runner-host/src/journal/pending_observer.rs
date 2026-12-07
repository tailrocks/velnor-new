// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::{Arc, atomic::AtomicUsize};

#[cfg(not(feature = "test-support"))]
pub(super) async fn observe_pending<T>(
    future: impl Future<Output = T>,
    _: Option<Arc<AtomicUsize>>,
) -> T {
    future.await
}

#[cfg(feature = "test-support")]
pub(super) async fn observe_pending<T>(
    future: impl Future<Output = T>,
    pending: Option<Arc<AtomicUsize>>,
) -> T {
    let Some(pending) = pending else {
        return future.await;
    };
    let mut future = Box::pin(future);
    std::future::poll_fn(|context| {
        let result = future.as_mut().poll(context);
        if result.is_pending() {
            pending.fetch_add(1, std::sync::atomic::Ordering::Release);
        }
        result
    })
    .await
}
