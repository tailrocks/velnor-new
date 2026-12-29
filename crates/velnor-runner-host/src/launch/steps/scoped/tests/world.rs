// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::{Exchange, Method, SessionRequest, Transport, TransportFail};

use crate::config::{HostConfig, RepositoryConnection};
use crate::journal::{
    AssignmentKey, CapacityLimits, ConnectionJournal, Journal, OperationalCapacityLimits,
    RequestAcquireState,
};
use crate::launch::{Drive, Lane, Rest, SelectedEngineContext};
use crate::scale_set::EnsureError;

use super::super::ScopedProvisioningOutcome;
use super::TestResult;
use super::world_setup::{authority, batch, profile, system_info};
use crate::launch::steps::authorize_offer_for_test;

pub(crate) const REQUEST_ID: i64 = 5;
pub(super) const ENGINE_ID: &str = "engine-test";
const FIRST_SAMPLE: &str = "ffffffffffffffffffffffffffffffff";
const SECOND_SAMPLE: &str = "eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee";
pub(crate) const HOST_CONFIG: &str = r#"schema = 2
[[connections]]
connection_id = "conn-test-1"
repository_id = 42
repository = "owner/repo"
credential_ref = "keychain:velnor.test/conn-test-1"
[connections.scale_set]
name = "ubuntu-26.04-scale-set"
labels = ["velnor", "ubuntu-26.04-scale-set"]
[connections.source_policy]
mode = "branch_restricted"
branches = ["main"]
tag_prefixes = []
events = ["push"]
pull_request_rules = []
[host]
max_jobs = 1
[host.resources]
runner_cpu_millicores = 2000
runner_memory_bytes = 4294967296
dind_cpu_millicores = 1000
dind_memory_bytes = 2147483648
operational_memory_reserve_bytes = 1073741824
[docker]
context = "orbstack"
platform = "linux/amd64"
endpoint = "unix:///docker.sock"
"#;
pub(super) const BINDING: &str = "INSERT INTO connection_runtime_bindings (connection_id, scale_set_id, scale_set_name, set_ownership, engine_id, docker_endpoint, platform) VALUES ('conn-test-1', 7, 'ubuntu-26.04-scale-set', 'created', 'engine-test', 'unix:///docker.sock', 'linux/amd64')";
const WORKFLOW: &str = r#"{"id":9,"path":".github/workflows/ci.yml"}"#;
const RUN: &str = r#"{"id":1,"event":"push","path":".github/workflows/ci.yml","head_branch":"main","head_sha":"1111111111111111111111111111111111111111","workflow_id":9,"run_attempt":1,"repository":{"id":42,"name":"repo","full_name":"owner/repo","private":true,"owner":{"login":"owner"}}}"#;

pub(super) struct RecordingLane {
    requests: Vec<String>,
}

impl RecordingLane {
    pub(super) fn acquire_requests(&self) -> usize {
        self.requests
            .iter()
            .filter(|path| path.ends_with("/acquirejobs"))
            .count()
    }
}

impl Transport for RecordingLane {
    fn exchange(&mut self, request: &SessionRequest) -> Result<Exchange, TransportFail> {
        self.requests.push(request.path.clone());
        let ids: Vec<i64> =
            serde_json::from_slice(&request.body).map_err(|_| TransportFail::Reset)?;
        Ok(Exchange {
            status: 200,
            body: format!(
                r#"{{"count":{},"value":{}}}"#,
                ids.len(),
                serde_json::to_string(&ids).map_err(|_| TransportFail::Reset)?
            )
            .into_bytes(),
        })
    }
}

impl Lane for RecordingLane {
    fn on_admin(&mut self) -> Result<(), EnsureError> {
        Ok(())
    }

    fn on_queue(&mut self) -> Result<(), EnsureError> {
        Ok(())
    }
}

struct GitHub;

impl Transport for GitHub {
    fn exchange(&mut self, request: &SessionRequest) -> Result<Exchange, TransportFail> {
        assert_eq!(request.method, Method::Get);
        let body = if request.path.ends_with("/repos/owner/repo/actions/runs/1") {
            RUN
        } else if request
            .path
            .ends_with("/repos/owner/repo/actions/workflows/9")
        {
            WORKFLOW
        } else {
            panic!("unexpected GitHub request {}", request.path);
        };
        Ok(Exchange {
            status: 200,
            body: body.as_bytes().to_vec(),
        })
    }
}

pub(crate) struct World {
    directory: tempfile::TempDir,
    journal: Journal,
    binding: RepositoryConnection,
    scope: ConnectionJournal,
    drive: Drive,
    engine: SelectedEngineContext,
    pub(super) lane: RecordingLane,
}

impl World {
    pub(crate) async fn new(assigned: bool) -> TestResult<Self> {
        let directory = tempfile::tempdir()?;
        let state = directory.path().join("state");
        std::fs::create_dir(&state)?;
        std::fs::write(state.join("host.toml"), HOST_CONFIG)?;
        let config = HostConfig::parse(HOST_CONFIG)?;
        let binding: RepositoryConnection =
            config.connections().first().ok_or("connection")?.clone();
        let journal = Journal::open(&directory.path().join("journal.db")).await?;
        journal.bind_engine(ENGINE_ID).await?;
        journal
            .configure_capacity_with_operational_limits(
                CapacityLimits {
                    jobs: 4,
                    cpu_millicores: 8_000,
                    memory_bytes: 18 << 30,
                },
                OperationalCapacityLimits {
                    cpu_millicores: 1_000,
                    memory_bytes: 1 << 30,
                },
            )
            .await?;
        journal.configure_storage_profile(profile()?).await?;
        let scope = journal.connection_scope(&binding).await?;
        journal.connection().await?.execute(BINDING, ()).await?;
        let policy = authority(&journal, &scope).await?;
        let selected = scope.engine_context().await?.ok_or("engine context")?;
        let engine = SelectedEngineContext::capture(&selected, &system_info())?;
        let batch = batch(REQUEST_ID, assigned);
        authorize_offer_for_test(&binding, &scope, &batch, REQUEST_ID, &mut GitHub)
            .await?
            .ok_or("source receipt")?;
        let mut drive = Drive::from_rest(
            7,
            "https://queue.example.com/messages".to_owned(),
            "queue-token".to_owned(),
            "admin-token".to_owned(),
            Rest {
                owner: "owner",
                repo: "repo",
                pat: "pat",
                connection: Some(&binding),
                authority_policy: Some(&policy),
                host_journal: Some(&journal),
                scoped_journal: Some(&scope),
                allocated_header: 1,
                source_authorized: true,
                admission_state: Some(&state),
            },
        );
        drive.docker_engine_id = Some(engine.engine_id().to_owned());
        Ok(Self {
            directory,
            journal,
            binding,
            scope,
            drive,
            engine,
            lane: RecordingLane {
                requests: Vec::new(),
            },
        })
    }

    pub(crate) fn binding(&self) -> &RepositoryConnection {
        &self.binding
    }

    pub(crate) fn engine(&self) -> &SelectedEngineContext {
        &self.engine
    }

    pub(crate) fn state_dir(&self) -> std::path::PathBuf {
        self.directory.path().join("state")
    }

    pub(crate) async fn host_config(&self) -> TestResult<HostConfig> {
        let config = HostConfig::parse(HOST_CONFIG)?;
        let connection = self.journal.connection().await?;
        let mut rows = connection
            .query(
                "SELECT policy_json FROM connection_job_authority_policies WHERE connection_id = ?1 ORDER BY generation DESC LIMIT 1",
                (self.binding.connection_id.as_str(),),
            )
            .await?;
        let policy: String = rows.next().await?.ok_or("policy")?.get(0)?;
        Ok(config.with_job_authority_policy_json(&self.binding.connection_id, &policy)?)
    }

    pub(crate) async fn acquire_request(
        &mut self,
        request_id: i64,
        assigned: bool,
    ) -> TestResult<ScopedProvisioningOutcome> {
        let authorized = batch(request_id, assigned);
        authorize_offer_for_test(
            &self.binding,
            &self.scope,
            &authorized,
            request_id,
            &mut GitHub,
        )
        .await?
        .ok_or("source receipt")?;
        let permit = crate::launch::resource_probe::permit_for_test_with_sample(
            self.engine.engine_id(),
            self.engine.docker_root_digest(),
            SECOND_SAMPLE,
        )
        .ok_or("start permit")?;
        super::super::acquire_authorized_request(
            &mut self.lane,
            &self.drive,
            request_id,
            permit,
            &self.engine,
        )
        .await
        .map_err(|error| format!("acquire: {error:?}").into())
    }

    pub(crate) fn scope(&self) -> &ConnectionJournal {
        &self.scope
    }

    pub(crate) fn journal(&self) -> &Journal {
        &self.journal
    }

    pub(crate) fn into_kept(self) -> (std::path::PathBuf, std::path::PathBuf) {
        let journal = self.journal.path().to_owned();
        let root = self.directory.keep();
        (journal, root)
    }

    pub(crate) async fn another_scope(&self) -> TestResult<ConnectionJournal> {
        self.journal
            .connection_scope(&self.binding)
            .await
            .map_err(Into::into)
    }

    pub(crate) async fn acquire(&mut self) -> TestResult<ScopedProvisioningOutcome> {
        let permit = crate::launch::resource_probe::permit_for_test_with_sample(
            self.engine.engine_id(),
            self.engine.docker_root_digest(),
            FIRST_SAMPLE,
        )
        .ok_or("start permit")?;
        super::super::acquire_authorized_request(
            &mut self.lane,
            &self.drive,
            REQUEST_ID,
            permit,
            &self.engine,
        )
        .await
        .map_err(|error| format!("acquire: {error:?}").into())
    }

    pub(crate) async fn acquire_state(&self) -> TestResult<Option<RequestAcquireState>> {
        let request = self
            .scope
            .assignment_identity(AssignmentKey::AssignedRequest {
                request_id: REQUEST_ID,
            })
            .await?;
        Ok(self.scope.request_acquire_state(&request).await?)
    }
}

pub(crate) async fn open_scope(path: &std::path::Path) -> TestResult<(Journal, ConnectionJournal)> {
    let config = HostConfig::parse(HOST_CONFIG)?;
    let binding = config.connections().first().ok_or("connection")?.clone();
    let journal = Journal::open(path).await?;
    let scope = journal.connection_scope(&binding).await?;
    Ok((journal, scope))
}

pub(crate) fn binding_from_config() -> TestResult<RepositoryConnection> {
    let config = HostConfig::parse(HOST_CONFIG)?;
    Ok(config.connections().first().ok_or("connection")?.clone())
}

pub(crate) async fn engine_for(scope: &ConnectionJournal) -> TestResult<SelectedEngineContext> {
    let selected = scope.engine_context().await?.ok_or("engine context")?;
    Ok(SelectedEngineContext::capture(&selected, &system_info())?)
}
