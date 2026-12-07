// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::Instant;

use velnor_runner_github::{QueueSession, refresh_session};

use super::{Admin, CLOSE_WAIT, admin_of};
use crate::config::RepositoryConnection;
use crate::https::HttpsTransport;
use crate::launch_blocking::ListenFault;
use crate::listen::map_listen;
use crate::rust_runner::controller::connection::Service;
use crate::scale_set::{open_binding_admin, open_removed_binding_admin};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::rust_runner::controller) enum Renewal {
    Visible,
    Identity,
}

impl From<Service> for Renewal {
    fn from(service: Service) -> Self {
        match service {
            Service::Serving => Self::Visible,
            Service::Retired | Service::Closed => Self::Identity,
        }
    }
}

pub(in crate::rust_runner::controller) fn close_deadline() -> Instant {
    Instant::now() + CLOSE_WAIT
}

pub(in crate::rust_runner::controller) fn renew_admin(
    pat: &str,
    binding: &RepositoryConnection,
    renewal: Renewal,
    deadline: Option<Instant>,
) -> Result<Admin, ListenFault> {
    let (_, connection) = match renewal {
        Renewal::Visible => open_binding_admin(pat, binding, deadline)?,
        Renewal::Identity => open_removed_binding_admin(pat, binding, deadline)?,
    };
    Ok(admin_of(&connection))
}

pub(in crate::rust_runner::controller) fn refresh(
    pat: &str,
    binding: &RepositoryConnection,
    admin: &Admin,
    scale_set_id: i64,
    session_id: &str,
    renewal: Renewal,
) -> Result<(Admin, QueueSession), ListenFault> {
    let mut transport = HttpsTransport::new(&admin.base)?;
    if let Ok(session) = refresh_session(&mut transport, scale_set_id, session_id, &admin.token) {
        return Ok((admin.clone(), session));
    }
    let renewed = renew_admin(pat, binding, renewal, None)?;
    let mut transport = HttpsTransport::new(&renewed.base)?;
    let session = refresh_session(&mut transport, scale_set_id, session_id, &renewed.token)
        .map_err(map_listen)?;
    Ok((renewed, session))
}

#[cfg(test)]
mod tests {
    use super::{Renewal, Service};

    #[test]
    fn only_a_serving_connection_renews_with_the_visibility_check() {
        assert_eq!(Renewal::from(Service::Serving), Renewal::Visible);
        assert_eq!(Renewal::from(Service::Retired), Renewal::Identity);
        assert_eq!(Renewal::from(Service::Closed), Renewal::Identity);
    }
}
