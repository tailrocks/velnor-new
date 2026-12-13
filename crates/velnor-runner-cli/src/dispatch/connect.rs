// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Read;
use std::path::Path;
use std::process::ExitCode;

use velnor_runner_host::{
    ConnectPlan, ConnectionId, HostConfig, HostError, KeychainReference, LaunchMode,
    NormalizedSecret, RepositoryConnection, RepositoryVisibility, connect_plan, import_secret,
    lookup_repository_visibility, read_secret,
};

use super::connect_authority as authority;
use super::connect_config::sample_config;
use super::connect_connection::connection_from;
pub(super) use super::connect_error::ConnectError;
use super::connection_state::{
    admission_lock, config_lock, connect_write_error, connection_absence_record,
    connection_binding_snapshot, connection_drain_marker, connection_drain_proof,
    connection_lifecycle_lock, connection_reactivation_proof, has_reactivation_proof, persist_host,
    read_connection_snapshot, read_host, same_connection_identity, store_token,
    write_reactivation_proof,
};
use super::marker::{marker_token, remove_marker_if_matches, remove_marker_path};

const KEYCHAIN_SERVICE: &str = "com.tailrocks.velnor.host";

pub(super) struct ConnectRequest<'a> {
    pub(super) state: &'a Path,
    pub(super) connection_id: &'a str,
    pub(super) repo: &'a str,
    pub(super) repository_id: i64,
    pub(super) job_authority_policy: Option<&'a Path>,
    pub(super) job_authority_inventory: Option<&'a Path>,
    pub(super) job_authority_generator_source_sha: Option<&'a str>,
    pub(super) job_authority_generator_artifact_sha256: Option<&'a str>,
    pub(super) job_authority_generation: Option<u64>,
    pub(super) scale_set: &'a str,
    pub(super) scale_set_labels: Vec<String>,
    pub(super) source_policy_mode: &'a str,
    pub(super) events: Vec<String>,
    pub(super) branches: Vec<String>,
    pub(super) tag_prefixes: Vec<String>,
    pub(super) pull_request_rules: Vec<String>,
    pub(super) organization: Option<&'a str>,
    pub(super) runner_group: Option<&'a str>,
    pub(super) platform: &'a str,
    pub(super) launch_mode: LaunchMode,
    pub(super) max_jobs: Option<u32>,
    pub(super) docker_context: Option<&'a str>,
    pub(super) endpoint: Option<&'a str>,
    pub(super) runner_cpu_millicores: Option<u64>,
    pub(super) runner_memory_bytes: Option<u64>,
    pub(super) dind_cpu_millicores: Option<u64>,
    pub(super) dind_memory_bytes: Option<u64>,
    pub(super) operational_memory_reserve_bytes: Option<u64>,
}

pub(super) fn connect(request: &ConnectRequest<'_>) -> ExitCode {
    let mut stdin = std::io::stdin();
    match connect_with(&mut stdin, KEYCHAIN_SERVICE, request) {
        Ok(()) => {
            println!("Connection saved.");
            ExitCode::SUCCESS
        }
        Err(ConnectError::Rejected) => {
            eprintln!("Connection rejected.");
            ExitCode::from(1)
        }
        Err(ConnectError::Secret(error) | ConnectError::Policy(error)) => {
            eprintln!("{error}");
            ExitCode::from(1)
        }
        Err(ConnectError::Lifecycle(error)) => {
            eprintln!("Connection lifecycle check failed: {error}");
            ExitCode::from(1)
        }
        Err(ConnectError::Lock) => {
            eprintln!("Config is locked.");
            ExitCode::from(1)
        }
        Err(ConnectError::Config) => {
            eprintln!("Config is invalid.");
            ExitCode::from(1)
        }
        Err(ConnectError::Write) => {
            eprintln!("Config write failed.");
            ExitCode::from(1)
        }
        Err(ConnectError::WriteUncertain) => {
            eprintln!("Configuration update is uncertain. Examine host.toml.");
            ExitCode::from(1)
        }
    }
}

pub(super) fn connect_with<R: Read>(
    input: &mut R,
    service: &str,
    request: &ConnectRequest<'_>,
) -> Result<(), ConnectError> {
    connect_with_store(input, service, request, import_secret, |secret, request| {
        lookup_repository_visibility(secret.pat()?, request.repository_id, request.repo)
    })
}

pub(super) fn connect_with_store<R, F, L>(
    input: &mut R,
    service: &str,
    request: &ConnectRequest<'_>,
    store: F,
    lookup: L,
) -> Result<(), ConnectError>
where
    R: Read,
    F: FnOnce(&str, &str, &NormalizedSecret) -> Result<(), HostError>,
    L: FnOnce(&NormalizedSecret, &ConnectRequest<'_>) -> Result<RepositoryVisibility, HostError>,
{
    use super::rust_mode::{Reconnect, reactivate};
    let reconnect = Reconnect::begin(request);
    connect_with_store_and_reactivate(input, service, request, store, lookup, reactivate)?;
    reconnect.map_or(Ok(()), |reconnect| reconnect.admitted(request.state))
}

pub(super) fn connect_with_store_and_reactivate<R, F, L, G>(
    input: &mut R,
    service: &str,
    request: &ConnectRequest<'_>,
    store: F,
    lookup: L,
    reactivate: G,
) -> Result<(), ConnectError>
where
    R: Read,
    F: FnOnce(&str, &str, &NormalizedSecret) -> Result<(), HostError>,
    L: FnOnce(&NormalizedSecret, &ConnectRequest<'_>) -> Result<RepositoryVisibility, HostError>,
    G: FnOnce(&Path, &RepositoryConnection) -> Result<bool, HostError>,
{
    let connection_id =
        ConnectionId::parse(request.connection_id).map_err(|_| ConnectError::Config)?;
    let _lifecycle_lock =
        connection_lifecycle_lock(request.state, &connection_id).map_err(|_| ConnectError::Lock)?;
    let _config_lock = config_lock(request.state).map_err(|_| ConnectError::Lock)?;
    let existing = read_host(request.state)?;
    let marker_path = connection_drain_marker(request.state, &connection_id);
    let marker = marker_token(&marker_path).map_err(|_| ConnectError::Rejected)?;
    let plan = Plan {
        request,
        service,
        existing: existing.as_ref(),
        connection_id: &connection_id,
        marker: marker.as_ref(),
    };
    let draft = plan.prepare(RepositoryVisibility::Private)?;
    let secret = read_secret(input).map_err(ConnectError::Secret)?;
    let visibility = lookup(&secret, request).map_err(ConnectError::Secret)?;
    let (connection, text) = if visibility.is_private() {
        draft
    } else {
        plan.prepare(visibility)?
    };
    let credential_ref = connection.credential_ref.clone();
    authorize_reactivation(request.state, &connection, marker.as_ref(), reactivate)?;
    store_token(&secret, &credential_ref, store)?;
    if let Some(token) = marker {
        persist_reconnected(request.state, &text, &connection, &marker_path, &token)
    } else {
        persist_host(request.state, &text)
    }
}

struct Plan<'a> {
    request: &'a ConnectRequest<'a>,
    service: &'a str,
    existing: Option<&'a HostConfig>,
    connection_id: &'a ConnectionId,
    marker: Option<&'a super::marker::MarkerToken>,
}

impl Plan<'_> {
    fn prepare(
        &self,
        visibility: RepositoryVisibility,
    ) -> Result<(RepositoryConnection, String), ConnectError> {
        let connection = requested_connection(
            self.request,
            self.service,
            self.existing,
            self.connection_id,
            self.marker,
            visibility,
        )?;
        let text = candidate_config(self.existing, self.request, &connection)?;
        Ok((connection, text))
    }
}

fn requested_connection(
    request: &ConnectRequest<'_>,
    service: &str,
    existing: Option<&HostConfig>,
    connection_id: &ConnectionId,
    marker: Option<&super::marker::MarkerToken>,
    visibility: RepositoryVisibility,
) -> Result<RepositoryConnection, ConnectError> {
    let snapshot = if marker.is_some() {
        let snapshot = read_connection_snapshot(request.state, connection_id)?
            .ok_or(ConnectError::Rejected)?;
        if existing
            .and_then(|config| config.connection(connection_id))
            .is_some_and(|configured| !configured.same_identity(&snapshot))
        {
            return Err(ConnectError::Rejected);
        }
        Some(snapshot)
    } else {
        None
    };
    let credential_ref = existing
        .and_then(|config| config.connection(connection_id))
        .map(|connection| connection.credential_ref.clone())
        .or_else(|| {
            snapshot
                .as_ref()
                .map(|connection| connection.credential_ref.clone())
        })
        .map_or_else(
            || {
                KeychainReference::parse(&format!("keychain:{service}/{}", connection_id.as_str()))
                    .map_err(|_| ConnectError::Config)
            },
            Ok,
        )?;
    let connection = connection_from(request, connection_id.clone(), credential_ref, visibility)?;
    if snapshot.as_ref().is_some_and(|snapshot| {
        !matches!(same_connection_identity(snapshot, &connection), Ok(true))
    }) {
        return Err(ConnectError::Rejected);
    }
    Ok(connection)
}

fn candidate_config(
    existing: Option<&HostConfig>,
    request: &ConnectRequest<'_>,
    connection: &RepositoryConnection,
) -> Result<String, ConnectError> {
    let requested = HostConfig::parse_draft(&sample_config(request, connection))
        .map_err(ConnectError::from_config)?;
    let candidate = match existing {
        None => requested,
        Some(current) => {
            if !same_shared_settings(current, &requested) {
                return Err(ConnectError::Rejected);
            }
            let mut candidate = current.clone();
            match current.connection(&connection.connection_id) {
                Some(stored) if stored.same_identity(connection) => candidate
                    .replace_connection_visibility(
                        &connection.connection_id,
                        connection.repository_visibility,
                    )
                    .map_err(ConnectError::from_config)?,
                Some(_) => return Err(ConnectError::Rejected),
                None => candidate
                    .add_connection(connection.clone())
                    .map_err(|_| ConnectError::Rejected)?,
            }
            candidate
        }
    };
    if connect_plan(existing, &candidate) == ConnectPlan::Rejected {
        return Err(ConnectError::Rejected);
    }
    let candidate = authority::apply(candidate, request, connection)?;
    if let Some(current) = existing {
        current
            .ensure_job_authority_rotation_settled(
                &candidate,
                request.state,
                &connection.connection_id,
            )
            .map_err(ConnectError::Policy)?;
    }
    candidate.to_toml().map_err(|_| ConnectError::Config)
}

fn authorize_reactivation<G>(
    state: &Path,
    connection: &RepositoryConnection,
    marker: Option<&super::marker::MarkerToken>,
    reactivate: G,
) -> Result<(), ConnectError>
where
    G: FnOnce(&Path, &RepositoryConnection) -> Result<bool, HostError>,
{
    let Some(token) = marker else {
        return Ok(());
    };
    if has_reactivation_proof(state, &connection.connection_id, connection, token)? {
        return Ok(());
    }
    if !reactivate(state, connection).map_err(ConnectError::Lifecycle)? {
        return Err(ConnectError::Rejected);
    }
    write_reactivation_proof(state, connection, token).map_err(connect_write_error)
}

pub(super) fn persist_reconnected(
    state: &Path,
    text: &str,
    connection: &RepositoryConnection,
    marker_path: &Path,
    token: &super::marker::MarkerToken,
) -> Result<(), ConnectError> {
    let _admission_lock = admission_lock(state).map_err(|_| ConnectError::Lock)?;
    if marker_token(marker_path).map_err(|_| ConnectError::Rejected)? != Some(token.clone()) {
        return Err(ConnectError::Rejected);
    }
    persist_host(state, text)?;
    if !remove_marker_if_matches(marker_path, token).map_err(connect_write_error)? {
        return Err(ConnectError::Rejected);
    }
    let id = &connection.connection_id;
    let _snapshot_cleanup = remove_marker_path(&connection_binding_snapshot(state, id));
    let _proof_cleanup = remove_marker_path(&connection_reactivation_proof(state, id));
    let _drain_proof_cleanup = remove_marker_path(&connection_drain_proof(state, id));
    let _absence_cleanup = remove_marker_path(&connection_absence_record(state, id));
    Ok(())
}

pub(super) fn same_shared_settings(current: &HostConfig, requested: &HostConfig) -> bool {
    current.host.max_jobs == requested.host.max_jobs
        && current.host.launch_mode == requested.host.launch_mode
        && current.same_resources(requested)
        && current.docker == requested.docker
}
