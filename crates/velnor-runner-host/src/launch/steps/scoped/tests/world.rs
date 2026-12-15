// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use bollard::models::SystemInfo;
use sha2::{Digest, Sha256};
use velnor_runner_github::{
    Exchange, InnerJob, InnerKind, Method, ParsedBatch, SessionRequest, SourceMetadata, Transport,
    TransportFail,
};

use crate::config::{ApprovedJobAuthorityPolicy, HostConfig, RepositoryConnection};
use crate::journal::{
    AssignmentKey, CapacityLimits, ConnectionJournal, Journal, OperationalCapacityLimits,
    RequestAcquireState, StorageInodePolicy, StorageMedium, StoragePoolLimit, StorageProfile,
    StorageRole, StorageRoleLimit,
};
use crate::launch::{Drive, Lane, Rest, SelectedEngineContext};
use crate::scale_set::EnsureError;

use super::{ScopedProvisioningOutcome, TestResult};

pub(super) const REQUEST_ID: i64 = 5;
const ENGINE_ID: &str = "engine-test";
const HOST_CONFIG: &str = r#"schema = 2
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
const BINDING: &str = "INSERT INTO connection_runtime_bindings (connection_id, scale_set_id, scale_set_name, set_ownership, engine_id, docker_endpoint, platform) VALUES ('conn-test-1', 7, 'ubuntu-26.04-scale-set', 'created', 'engine-test', 'unix:///docker.sock', 'linux/amd64')";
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
        Ok(Exchange {
            status: 200,
            body: format!(r#"{{"count":1,"value":[{REQUEST_ID}]}}"#).into_bytes(),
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

pub(super) struct World {
    _directory: tempfile::TempDir,
    journal: Journal,
    binding: RepositoryConnection,
    scope: ConnectionJournal,
    drive: Drive,
    engine: SelectedEngineContext,
    pub(super) lane: RecordingLane,
}

impl World {
    pub(super) async fn new(assigned: bool) -> TestResult<Self> {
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
                    jobs: 2,
                    cpu_millicores: 4_000,
                    memory_bytes: 9 << 30,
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
        let batch = batch(assigned);
        super::super::super::offer_authorization::authorize_offer_with_transport(
            Some(&binding),
            Some(&scope),
            "pat",
            &batch,
            REQUEST_ID,
            &mut GitHub,
        )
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
            _directory: directory,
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

    pub(super) fn scope(&self) -> &ConnectionJournal {
        &self.scope
    }

    pub(super) fn journal(&self) -> &Journal {
        &self.journal
    }

    pub(super) fn into_kept(self) -> (std::path::PathBuf, std::path::PathBuf) {
        let journal = self.journal.path().to_owned();
        let root = self._directory.keep();
        (journal, root)
    }

    pub(super) fn queue_token(&self) -> &str {
        &self.drive.queue_token
    }

    pub(super) async fn another_scope(&self) -> TestResult<ConnectionJournal> {
        self.journal
            .connection_scope(&self.binding)
            .await
            .map_err(Into::into)
    }

    pub(super) async fn acquire(&mut self) -> TestResult<ScopedProvisioningOutcome> {
        let permit = crate::launch::resource_probe::permit_for_test(
            self.engine.engine_id(),
            self.engine.docker_root_digest(),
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

    pub(super) async fn acquire_state(&self) -> TestResult<Option<RequestAcquireState>> {
        let request = self
            .scope
            .assignment_identity(AssignmentKey::AssignedRequest {
                request_id: REQUEST_ID,
            })
            .await?;
        Ok(self.scope.request_acquire_state(&request).await?)
    }
}

pub(super) async fn open_scope(path: &std::path::Path) -> TestResult<(Journal, ConnectionJournal)> {
    let config = HostConfig::parse(HOST_CONFIG)?;
    let binding = config.connections().first().ok_or("connection")?.clone();
    let journal = Journal::open(path).await?;
    let scope = journal.connection_scope(&binding).await?;
    Ok((journal, scope))
}

fn batch(assigned: bool) -> ParsedBatch {
    ParsedBatch {
        message_id: 9,
        raw_body: String::new(),
        statistics: None,
        jobs: vec![InnerJob {
            kind: if assigned {
                InnerKind::Assigned
            } else {
                InnerKind::Available
            },
            request_id: Some(REQUEST_ID),
            runner_id: None,
            runner_name: None,
            result: None,
            job_id: None,
            labels: Vec::new(),
            fields: Vec::new(),
            source: SourceMetadata {
                owner_name: Some("owner".to_owned()),
                repository_name: Some("repo".to_owned()),
                job_workflow_ref: Some(
                    "owner/repo/.github/workflows/ci.yml@refs/heads/main".to_owned(),
                ),
                workflow_run_id: Some(1),
                event_name: Some("push".to_owned()),
            },
        }],
    }
}

fn system_info() -> SystemInfo {
    SystemInfo {
        id: Some(ENGINE_ID.to_owned()),
        docker_root_dir: Some("/var/lib/docker".to_owned()),
        os_type: Some("linux".to_owned()),
        architecture: Some("x86_64".to_owned()),
        ..SystemInfo::default()
    }
}

async fn authority(
    journal: &Journal,
    scope: &ConnectionJournal,
) -> TestResult<ApprovedJobAuthorityPolicy> {
    let binding = scope.source_authorization_binding().await?;
    let binding = binding.binding_digest();
    let mut value = serde_json::json!({"schema_version":2,"connection_id":"conn-test-1","binding_sha256":binding,"generation":1,"policy_sha256":"0".repeat(64),"generator":{"source_sha":"1".repeat(40),"artifact_sha256":"2".repeat(64)},"workflows":[{"repository_id":42,"path":".github/workflows/ci.yml","content_sha256":"3".repeat(64),"calls":[],"jobs":[]}]});
    let policy: ApprovedJobAuthorityPolicy = serde_json::from_value(value.clone())?;
    let digest = crate::digest_hex::lowercase_hex(&Sha256::digest(policy.canonical_json()?));
    value["policy_sha256"] = serde_json::json!(digest);
    let policy: ApprovedJobAuthorityPolicy = serde_json::from_value(value)?;
    let json = serde_json::to_string(&policy)?;
    let connection = journal.connection().await?;
    for sql in [
        format!(
            "INSERT INTO connection_job_authority_policies (connection_id,generation,binding_digest,policy_digest,policy_json) VALUES ('conn-test-1',1,'{binding}','{digest}','{json}')"
        ),
        format!(
            "INSERT INTO connection_active_job_authority (connection_id,generation,policy_digest) VALUES ('conn-test-1',1,'{digest}')"
        ),
        format!(
            "INSERT INTO connection_scale_set_intents(connection_id,binding_digest,repository_id,repository,selector_name,selector_labels,runner_group_id,state,remote_id,remote_name,remote_labels,disable_update,ownership) VALUES('conn-test-1','{binding}',42,'owner/repo','ubuntu-26.04-scale-set','[\"velnor\",\"ubuntu-26.04-scale-set\"]',1,'created',7,'ubuntu-26.04-scale-set','[\"velnor\",\"ubuntu-26.04-scale-set\"]',1,'created')"
        ),
    ] {
        connection.execute(&sql, ()).await?;
    }
    Ok(policy)
}

fn profile() -> TestResult<StorageProfile> {
    let disk_pool = "0".repeat(64);
    let mut pools = vec![StoragePoolLimit::new_with_inode_policy(
        disk_pool.clone(),
        StorageMedium::Disk,
        StorageInodePolicy::Finite,
        80_000_000_000,
        800_000,
        0,
        0,
    )?];
    let mut roles = Vec::new();
    for (index, role) in StorageRole::PHYSICAL.into_iter().enumerate() {
        let medium = role.contract().ok_or("role contract")?.medium;
        let disk = medium == StorageMedium::Disk;
        let pool = if disk {
            disk_pool.clone()
        } else {
            format!("{:064x}", index + 1)
        };
        if !disk {
            pools.push(StoragePoolLimit::new_with_inode_policy(
                pool.clone(),
                medium,
                StorageInodePolicy::Finite,
                64 << 20,
                4096,
                0,
                0,
            )?);
        }
        roles.push(StorageRoleLimit::new(
            role,
            pool,
            medium,
            64 << 20,
            4096,
            if disk { 0 } else { 64 << 20 },
        )?);
    }
    let work = roles
        .iter()
        .find(|r| r.role() == StorageRole::RunnerWork)
        .ok_or("work role")?
        .pool_id()
        .to_owned();
    for role in [StorageRole::CacheLive, StorageRole::CacheStage] {
        roles.push(StorageRoleLimit::new_alias(
            role,
            work.clone(),
            StorageMedium::Tmpfs,
            StorageRole::RunnerWork,
            1 << 20,
            128,
        )?);
    }
    Ok(StorageProfile::new("b".repeat(32), pools, roles)?)
}
