// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub(crate) mod world;
mod world_setup;

use crate::journal::RequestAcquireState;

use super::ScopedProvisioningOutcome;
use world::World;

fn kind(outcome: &ScopedProvisioningOutcome) -> &'static str {
    match outcome {
        ScopedProvisioningOutcome::NoStart => "no start",
        ScopedProvisioningOutcome::KnownNoAcquire(_) => "known no acquire",
        ScopedProvisioningOutcome::Acquired(_) => "acquired",
        ScopedProvisioningOutcome::Recovered(_) => "recovered",
    }
}

pub(crate) type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

#[tokio::test(flavor = "multi_thread")]
async fn an_assigned_offer_is_never_acquired() -> TestResult<()> {
    let mut world = World::new(true).await?;
    let outcome = world.acquire().await?;
    assert_eq!(kind(&outcome), "acquired");
    assert_eq!(world.lane.acquire_requests(), 0);
    assert_eq!(
        world.acquire_state().await?,
        Some(RequestAcquireState::Acquired)
    );
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn an_available_offer_is_acquired_once() -> TestResult<()> {
    let mut world = World::new(false).await?;
    let outcome = world.acquire().await?;
    assert_eq!(kind(&outcome), "acquired");
    assert_eq!(world.lane.acquire_requests(), 1);
    assert_eq!(
        world.acquire_state().await?,
        Some(RequestAcquireState::Acquired)
    );
    Ok(())
}
