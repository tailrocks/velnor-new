// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

use velnor_runner_github::{
    AdminConnectionCall, Exchange, SessionRequest, Transport, TransportFail, admin_connection,
    create_session,
    workflow_run::{RepositoryTarget, RepositoryVisibility, get_repository_scope},
};

use crate::{
    config::RepositoryConnection,
    connect::SetOwnership,
    host_controller::loop_driver::state::{
        AdminRefreshSchedule, PreparedConnection, PreparedSetup, SessionCredentials,
    },
    https::HttpsTransport,
    journal::{AssignmentIdentity, ConnectionJournal, Journal},
    launch::{SelectedEngineContext, VerifiedWorkerImages, scoped_runtime::RunnerReadyRegistry},
    listen::{Secret, link_from_admin},
    scale_set::EnsuredSet,
    worker::guest_image::write_guest_image,
};

use super::TestResult;
pub(super) use crate::launch::steps::scoped::tests::world::REQUEST_ID;
use crate::launch::steps::scoped::tests::world::{self, World};

pub(super) const SECOND_REQUEST_ID: i64 = 6;
pub(super) const NEIGHBOR: i64 = 11;
const IMAGE_ID: &str = "sha256:4444444444444444444444444444444444444444444444444444444444444444";

pub(super) struct Seeded {
    pub(super) request_id: i64,
    pub(super) request: AssignmentIdentity,
    pub(super) reservation: i64,
    pub(super) generation: u64,
    pub(super) policy: String,
}

pub(super) struct Case {
    pub(super) world: World,
    pub(super) requests: Vec<Seeded>,
}

impl Case {
    pub(super) fn prepared(&self, with_credentials: bool) -> TestResult<PreparedConnection> {
        prepared_from(
            self.world.binding().clone(),
            self.world.scope().clone(),
            self.world.engine(),
            &self.world.state_dir(),
            with_credentials,
        )
    }

    pub(super) fn seeded(&self, request_id: i64) -> TestResult<&Seeded> {
        self.requests
            .iter()
            .find(|seeded| seeded.request_id == request_id)
            .ok_or_else(|| "seeded request missing".into())
    }
}

pub(super) async fn seed_authorized() -> TestResult<Case> {
    let world = World::new(false).await?;
    super::rows::insert_neighbor(&world).await?;
    Ok(Case {
        world,
        requests: Vec::new(),
    })
}

pub(super) async fn seed_acquired() -> TestResult<Case> {
    let mut world = World::new(false).await?;
    let outcome = world.acquire().await?;
    let seeded = seeded(outcome, REQUEST_ID)?;
    super::rows::insert_neighbor(&world).await?;
    Ok(Case {
        world,
        requests: vec![seeded],
    })
}

pub(super) async fn seed_one(assigned: bool, fence: Option<i64>) -> TestResult<Case> {
    let mut world = World::new(assigned).await?;
    let outcome = world.acquire().await?;
    let seeded = seeded(outcome, REQUEST_ID)?;
    super::rows::rewind(&world, REQUEST_ID, fence).await?;
    super::rows::insert_neighbor(&world).await?;
    Ok(Case {
        world,
        requests: vec![seeded],
    })
}

pub(super) async fn seed_two(
    first_assigned: bool,
    first_fence: Option<i64>,
    second_assigned: bool,
    second_fence: Option<i64>,
) -> TestResult<Case> {
    let mut world = World::new(first_assigned).await?;
    let first = world.acquire().await?;
    let first = seeded(first, REQUEST_ID)?;
    let second = world
        .acquire_request(SECOND_REQUEST_ID, second_assigned)
        .await?;
    let second = seeded(second, SECOND_REQUEST_ID)?;
    super::rows::rewind(&world, REQUEST_ID, first_fence).await?;
    super::rows::rewind(&world, SECOND_REQUEST_ID, second_fence).await?;
    super::rows::insert_neighbor(&world).await?;
    Ok(Case {
        world,
        requests: vec![first, second],
    })
}

fn seeded(
    outcome: crate::launch::steps::ScopedProvisioningOutcome,
    request_id: i64,
) -> TestResult<Seeded> {
    let crate::launch::steps::ScopedProvisioningOutcome::Acquired(acquired) = outcome else {
        let kind = match outcome {
            crate::launch::steps::ScopedProvisioningOutcome::NoStart => "no start",
            crate::launch::steps::ScopedProvisioningOutcome::KnownNoAcquire(_) => {
                "known no acquire"
            }
            crate::launch::steps::ScopedProvisioningOutcome::Recovered(_) => "recovered",
            crate::launch::steps::ScopedProvisioningOutcome::Acquired(_) => "acquired",
        };
        return Err(format!("seed did not record an acquired reservation: {kind}").into());
    };
    Ok(Seeded {
        request_id,
        request: acquired.request().clone(),
        reservation: acquired.reservation_id(),
        generation: acquired.authority_generation(),
        policy: acquired.authority_digest().to_owned(),
    })
}

pub(super) async fn bind_session(prepared: &mut PreparedConnection) -> TestResult<()> {
    let nonce = "0123456789abcdef0123456789abcdef";
    prepared.scope.prepare_session_create(nonce).await?;
    let claim = prepared
        .scope
        .claim_session_create(nonce)
        .await?
        .ok_or("session claim")?;
    let bound = prepared
        .scope
        .record_created_session(&claim, "session-test", 1)
        .await?;
    prepared.session_intent = bound.intent_id();
    Ok(())
}

pub(super) fn prepared_from(
    binding: RepositoryConnection,
    scope: ConnectionJournal,
    engine: &SelectedEngineContext,
    state_dir: &std::path::Path,
    with_credentials: bool,
) -> TestResult<PreparedConnection> {
    let images = VerifiedWorkerImages::for_test(engine, &"1".repeat(40), IMAGE_ID, IMAGE_ID)?;
    let guest_image = write_guest_image(state_dir, &binding, &images)?;
    let credentials = if with_credentials {
        Some(credentials(&binding)?)
    } else {
        None
    };
    let set = EnsuredSet {
        id: 7,
        ownership: SetOwnership::Created,
        name: binding.scale_set.name().to_owned(),
        runner_group_id: 1,
        disable_update: false,
        labels: binding.scale_set.labels().to_vec(),
    };
    Ok(PreparedConnection {
        binding,
        scope,
        set_id: 7,
        setup: PreparedSetup {
            set,
            groups: Vec::new(),
            captured_at_unix_ms: 0,
        },
        session_intent: 0,
        assigned_total: None,
        poll_cursor: 0,
        poll_retry_at: None,
        restore_retry_at: None,
        guest_image,
        completion: None,
        credentials,
        runner_ready: RunnerReadyRegistry::new(),
        ready_intents: BTreeMap::new(),
        authorizing: BTreeMap::new(),
        pending_bootstrap: BTreeMap::new(),
        unkeyed_bootstrap: Vec::new(),
        authorized: BTreeMap::new(),
        pending_authorization: BTreeMap::new(),
        unkeyed_authorization: Vec::new(),
        pending_acquired_recovery: BTreeMap::new(),
        unkeyed_acquired_recovery: Vec::new(),
        admin_refresh: AdminRefreshSchedule::due_at(Instant::now()),
        recovery_pass: 0,
    })
}

fn credentials(binding: &RepositoryConnection) -> TestResult<SessionCredentials> {
    let mut github = FakeGitHub;
    let repository = get_repository_scope(
        &mut github,
        RepositoryTarget {
            id: 42,
            owner: "owner",
            name: "repo",
            visibility: RepositoryVisibility::Private,
        },
        "pat",
    )?;
    let admin = admin_connection(
        &mut github,
        &AdminConnectionCall {
            config_url: "https://github.com/owner/repo",
            registration_token: "registration",
        },
    )?;
    let transport = HttpsTransport::new("https://actions.test")?;
    let link = link_from_admin(transport, admin, binding, &repository)?;
    let session = create_session(&mut github, 7, "velnor-host", "admin-token")?;
    Ok(SessionCredentials {
        link,
        session,
        github_pat: Secret::new("pat"),
    })
}

struct FakeGitHub;

impl Transport for FakeGitHub {
    fn exchange(&mut self, request: &SessionRequest) -> Result<Exchange, TransportFail> {
        let body = if request.path.ends_with("/repos/owner/repo") {
            r#"{"id":42,"name":"repo","full_name":"owner/repo","private":true,"owner":{"login":"owner"}}"#
        } else if request.path == "/actions/runner-registration" {
            r#"{"url":"https://actions.test","token":"admin-token"}"#
        } else if request.path.ends_with("/sessions") {
            r#"{"sessionId":"session-test","messageQueueUrl":"https://actions.test/queue","messageQueueAccessToken":"queue-token"}"#
        } else {
            return Err(TransportFail::Reset);
        };
        Ok(Exchange {
            status: 200,
            body: body.as_bytes().to_vec(),
        })
    }
}

pub(super) async fn reopen(path: &std::path::Path) -> TestResult<(Journal, ConnectionJournal)> {
    world::open_scope(path).await
}

pub(super) async fn resume_with_context(
    scope: &ConnectionJournal,
    journal: &Journal,
    prepared: &mut PreparedConnection,
    admission_ready: bool,
) -> TestResult<()> {
    let config = crate::config::HostConfig::parse(world::HOST_CONFIG)?;
    let selected_engine = world::engine_for(scope).await?;
    let state = tempfile::tempdir()?;
    let images =
        VerifiedWorkerImages::for_test(&selected_engine, &"1".repeat(40), IMAGE_ID, IMAGE_ID)?;
    let docker_dir = tempfile::tempdir()?;
    let socket = docker_dir.path().join("docker.sock");
    let listener = tokio::net::UnixListener::bind(&socket)?;
    let docker = crate::docker_client::connect_unix(&socket.to_string_lossy())?;
    let image_authority = Arc::new(crate::launch::ImageAuthority::parse("token")?);
    let context = crate::host_controller::loop_driver::polling::PositivePollContext {
        config: &config,
        journal,
        docker: &docker,
        selected_engine: &selected_engine,
        worker_images: &images,
        state: state.path(),
        image_authority: &image_authority,
        admission_ready,
        retirement_budget: Duration::from_secs(120),
    };
    crate::host_controller::loop_driver::polling::requested_acquires::resume(prepared, &context)
        .await?;
    drop(listener);
    Ok(())
}

pub(super) async fn reopened_prepared(
    scope: &ConnectionJournal,
    with_credentials: bool,
) -> TestResult<PreparedConnection> {
    let binding = world::binding_from_config()?;
    let engine = world::engine_for(scope).await?;
    let state = tempfile::tempdir()?;
    let prepared = prepared_from(
        binding,
        scope.clone(),
        &engine,
        state.path(),
        with_credentials,
    )?;
    Ok(prepared)
}
