// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::owned;
use crate::config::RepositoryConnection;
use crate::error::{HostError, RustRunnerFailure};
use crate::launch_blocking::ListenFault;
use crate::scale_set::EnsureError;

pub(super) fn recorded_set_held(recorded: i64) -> ListenFault {
    eprintln!(
        "rust-runner startup held: the ownership record holds scale set {recorded}, which GitHub does not list under this name; run `velnor-host disconnect`, then connect again"
    );
    HostError::RustRunner(RustRunnerFailure::SetHeld).into()
}

fn other_set_listed(recorded: i64, listed: i64) -> ListenFault {
    eprintln!(
        "rust-runner startup held: the ownership record holds scale set {recorded}, but GitHub lists this name under scale set {listed}; delete scale set {listed} by its id in the runner settings of the repository or organization, run `velnor-host disconnect`, then connect again"
    );
    HostError::RustRunner(RustRunnerFailure::SetHeld).into()
}

pub(super) fn refused(error: &EnsureError) -> bool {
    matches!(error, EnsureError::Unexpected { status, .. } if (400..500).contains(status))
}

pub(super) fn adopt(
    state: &Path,
    binding: &RepositoryConnection,
    intent: &owned::Owned,
    scale_set_id: i64,
) -> Result<(), ListenFault> {
    let connection = &binding.connection_id;
    let recorded = owned::bound(state, connection)?;
    if recorded == Some(scale_set_id) {
        return Ok(());
    }
    if let Some(recorded) = recorded {
        return Err(other_set_listed(recorded, scale_set_id));
    }
    if owned::adoptable(state, connection, intent)? {
        return Ok(owned::bind(state, connection, intent, scale_set_id)?);
    }
    if binding.organization.is_some() {
        return Err(EnsureError::Uncertain.into());
    }
    Ok(())
}
