// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::HostError;
use crate::host_controller::loop_driver::state::PreparedConnection;
use crate::journal::{AssignedAcquireResult, AssignmentIdentity, RequestedAcquireEvidence};
use crate::scale_set::EnsureError;

pub(super) async fn resume(prepared: &mut PreparedConnection) -> Result<(), HostError> {
    let evidence = prepared.scope.requested_acquire_evidence().await?;
    if needs_transport(&evidence) && prepared.credentials.is_none() {
        return Err(HostError::Keychain);
    }
    for item in evidence {
        match item {
            RequestedAcquireEvidence::Unknown => {}
            RequestedAcquireEvidence::Unsent {
                request,
                reservation_id: _,
                already_assigned: true,
            } => record_local_acquire(prepared, &request).await?,
            RequestedAcquireEvidence::Unsent {
                request,
                reservation_id: _,
                already_assigned: false,
            } => post_unsent(prepared, request).await?,
        }
    }
    Ok(())
}

fn needs_transport(evidence: &[RequestedAcquireEvidence]) -> bool {
    evidence.iter().any(|item| {
        matches!(
            item,
            RequestedAcquireEvidence::Unsent {
                already_assigned: false,
                ..
            }
        )
    })
}

async fn record_local_acquire(
    prepared: &PreparedConnection,
    request: &AssignmentIdentity,
) -> Result<(), HostError> {
    let request_id = request.request_id().ok_or(HostError::Identity)?;
    prepared
        .scope
        .record_request_acquire(request, AssignedAcquireResult::Returned(vec![request_id]))
        .await
}

async fn post_unsent(
    prepared: &mut PreparedConnection,
    request: AssignmentIdentity,
) -> Result<(), HostError> {
    let Some(credentials) = prepared.credentials.as_mut() else {
        return Err(HostError::Keychain);
    };
    let token = credentials.session.token().to_owned();
    let admin = credentials.link.base().to_owned();
    let mut lane = crate::launch::HostLane::new(&mut credentials.link, admin, None);
    accepted(
        crate::launch::steps::run_claimed(
            &mut lane,
            &token,
            &prepared.scope,
            crate::launch::steps::ClaimedAcquire::new(request),
            false,
        )
        .await,
    )
}

fn accepted(
    result: Result<crate::launch::steps::AcquireDisposition, EnsureError>,
) -> Result<(), HostError> {
    match result {
        Ok(_) | Err(EnsureError::Uncertain) => Ok(()),
        Err(error) => Err(HostError::poll(&error)),
    }
}
