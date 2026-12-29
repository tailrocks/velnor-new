// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::HostError;
use crate::host_controller::loop_driver::polling::PositivePollContext;
use crate::host_controller::loop_driver::state::PreparedConnection;
use crate::journal::{AssignedAcquireResult, AssignmentIdentity, RequestedAcquireEvidence};
use crate::scale_set::EnsureError;

pub(super) async fn resume(
    prepared: &mut PreparedConnection,
    context: &PositivePollContext<'_>,
) -> Result<(), HostError> {
    if !context.admission_ready {
        return Ok(());
    }
    let evidence = prepared.scope.requested_acquire_evidence().await?;
    for item in evidence {
        let outcome = match item {
            RequestedAcquireEvidence::Unknown => Ok(()),
            RequestedAcquireEvidence::Unsent {
                request,
                reservation_id: _,
                already_assigned: true,
            } => record_local_acquire(prepared, &request).await,
            RequestedAcquireEvidence::Unsent {
                request,
                reservation_id: _,
                already_assigned: false,
            } => post_unsent(prepared, request).await,
        };
        if let Err(error) = outcome {
            eprintln!(
                "The controller cannot resume a requested acquire. connection={} reason={error}",
                prepared.binding.connection_id
            );
        }
    }
    Ok(())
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
    let request_id = request.request_id();
    match crate::launch::steps::run_claimed(
        &mut lane,
        &token,
        &prepared.scope,
        crate::launch::steps::ClaimedAcquire::new(request),
        false,
    )
    .await
    {
        Ok(_) => Ok(()),
        Err(EnsureError::Uncertain) => {
            eprintln!(
                "The controller leaves a requested acquire held. connection={} request={request_id:?} reason={}",
                prepared.binding.connection_id,
                EnsureError::Uncertain
            );
            Ok(())
        }
        Err(error) => Err(HostError::poll(&error)),
    }
}
