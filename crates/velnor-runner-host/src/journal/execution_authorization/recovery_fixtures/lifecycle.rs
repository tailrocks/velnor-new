// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::{
    Exchange, InnerJob, InnerKind, Method, ParsedBatch, RunnerReference, SessionRequest,
    SourceMetadata, Transport, TransportFail,
};

use crate::config::{ApprovedJobAuthorityPolicy, HostConfig, RepositoryConnection, RunnerPlatform};
use crate::journal::execution_authorization::ExecutionProofProgress;
use crate::journal::{
    AssignedAcquireResult, AssignmentIdentity, AssignmentKey, CapacityLimits, ConnectionJournal,
    CreatedScaleSetResponse, Journal, OperationalCapacityLimits, RequestPhysicalReservationResult,
    ReservationRequest, ScaleSetCreateRequest, StorageInodePolicy, StorageMedium, StoragePoolLimit,
    StorageProfile, StorageRole, StorageRoleLimit, VerifiedMetadataInitialization,
    VerifiedMetadataInitializationHandoff,
};
use crate::launch::bootstrap::{
    BootstrapContainerRole, BootstrapStartReceipt, VerifiedBootstrapContainerCreated,
    VerifiedBootstrapMountHandoff, VerifiedCreatedStorageObject, VerifiedStorageNetworkCreated,
    storage_resource_binding_for_test,
};
use crate::launch::execution_authorization::{AuthorizedExecutionSource, ExecutionSourceRequest};
use crate::launch::permit_for_test_with_sample;
use crate::worker::execution_authorization::{
    ExecutionChallengePublicationReceipt, VerifiedProofChannelBinding,
};
use crate::worker::storage_initialization::request_result::parse_ready;
use crate::worker::storage_initialization::{
    ObservedStorageInitialization, StorageInitializationImage, StorageInitializationLimits,
    StorageInitializerCreateResponse, VerifiedStorageInitializerAwaitingHandoff,
    VerifiedStorageInitializerCreated, VerifiedStorageInitializerRemoved,
    VerifiedStorageInitializerResult, VerifiedStorageInitializerStarted,
};

use super::{TestResult, channel};

pub(super) const ENGINE_ID: &str = "01234567-89ab-cdef-0123-456789abcdef";
pub(super) const ROOT_DIGEST: &str =
    "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const SCALE_SET_ID: i64 = 7;
const IMAGE_ID: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";

pub(super) struct Fixture {
    scope: ConnectionJournal,
    binding: RepositoryConnection,
    profile: StorageProfile,
    policy: ApprovedJobAuthorityPolicy,
}

pub(super) struct ReadyExecution {
    pub(super) intent_id: i64,
    pub(super) channel: VerifiedProofChannelBinding,
    pub(super) metadata: VerifiedMetadataInitialization,
}

struct InitializationRecord {
    observed: ObservedStorageInitialization,
    held: VerifiedMetadataInitializationHandoff,
}

struct ReservedExecution {
    request: AssignmentIdentity,
    request_id: i64,
    reservation_id: i64,
    intent_id: i64,
    budget: crate::worker::ResourceBudget,
    runner: RunnerReference,
    runner_container_id: String,
    dind_container_id: String,
    source_metadata: SourceMetadata,
}

impl Fixture {
    pub(super) const fn scope(&self) -> &ConnectionJournal {
        &self.scope
    }

    pub(super) async fn new(journal: &Journal, config: &HostConfig) -> TestResult<Self> {
        journal.bind_engine(ENGINE_ID).await?;
        let binding = config.connections().first().ok_or("connection")?.clone();
        let scope = journal.connection_scope(&binding).await?;
        scope
            .bind_engine_context(ENGINE_ID, "unix:///docker.sock", "linux/amd64")
            .await?;
        scope.install_job_authority_policy(config).await?;
        journal
            .configure_capacity_with_operational_limits(
                CapacityLimits {
                    jobs: 2,
                    cpu_millicores: 8_000,
                    memory_bytes: 18 << 30,
                },
                OperationalCapacityLimits {
                    cpu_millicores: 1_000,
                    memory_bytes: 1 << 30,
                },
            )
            .await?;
        let profile = storage_profile()?;
        journal.configure_storage_profile(profile.clone()).await?;
        let create = ScaleSetCreateRequest::new(&binding, 1)?;
        let record = scope.prepare_scale_set_create(&create).await?;
        let claim = scope
            .claim_scale_set_create(&record)
            .await?
            .ok_or("scale-set claim")?;
        let created = CreatedScaleSetResponse::verified(
            &create,
            SCALE_SET_ID,
            binding.scale_set.name(),
            binding.scale_set.labels(),
            true,
        )?;
        scope.record_scale_set_created(claim, created).await?;
        let policy = config
            .validated_job_authority_policy(scope.connection_id())?
            .ok_or("job authority policy")?;
        Ok(Self {
            scope,
            binding,
            profile,
            policy: policy.clone(),
        })
    }

    pub(super) async fn prepare_execution(&self, request_id: i64) -> TestResult<ReadyExecution> {
        let reserved = self.reserve_execution(request_id).await?;
        let ready = self.bind_execution(&reserved).await?;
        self.finish_execution(&reserved, ready).await
    }

    async fn reserve_execution(&self, request_id: i64) -> TestResult<ReservedExecution> {
        let source_metadata = source_metadata();
        self.record_request_source(request_id, &source_metadata)
            .await?;
        let request = self
            .scope
            .assignment_identity(AssignmentKey::AssignedRequest { request_id })
            .await?;
        let sample_generation_id = format!("{request_id:032x}");
        let permit = permit_for_test_with_sample(ENGINE_ID, ROOT_DIGEST, &sample_generation_id)
            .ok_or("start permit")?;
        let budget = permit.resource_budget();
        let admission = permit
            .storage_provisioning_admission(&self.profile, ENGINE_ID, ROOT_DIGEST)
            .ok_or("storage admission")?;
        let nonce = format!("{:032x}", request_id + 1_000);
        let assignment = self
            .scope
            .assignment_identity(AssignmentKey::Remote {
                kind: "runner".to_owned(),
                subject: nonce.clone(),
            })
            .await?;
        let reserved = self
            .scope
            .try_reserve_and_claim_request_acquire(
                ReservationRequest {
                    assignment: &assignment,
                    engine_id: ENGINE_ID,
                    docker_root_digest: ROOT_DIGEST,
                    cpu_millicores: budget.pair().cpu_millicores,
                    memory_bytes: budget.pair().memory_bytes,
                    sample_generation_id: &sample_generation_id,
                },
                permit,
                admission,
                &request,
            )
            .await?;
        let (reservation_id, intent_id) = acquired_reservation(&reserved)?;
        self.scope
            .record_request_acquire(&request, AssignedAcquireResult::Returned(vec![request_id]))
            .await?;
        Ok(ReservedExecution {
            request,
            request_id,
            reservation_id,
            intent_id,
            budget,
            runner: RunnerReference {
                id: request_id + 1_000,
                name: format!("v{nonce}"),
                runner_scale_set_id: SCALE_SET_ID,
            },
            runner_container_id: format!("c{request_id:063x}"),
            dind_container_id: format!("d{request_id:063x}"),
            source_metadata,
        })
    }

    async fn bind_execution(&self, reserved: &ReservedExecution) -> TestResult<ReadyExecution> {
        let initialization = self
            .record_resources(
                reserved.reservation_id,
                reserved.intent_id,
                reserved.budget,
                &reserved.runner_container_id,
                &reserved.dind_container_id,
            )
            .await
            .map_err(|error| format!("record resources: {error:?}"))?;
        let plan = self
            .scope
            .storage_provisioning_plan(reserved.reservation_id)
            .await?
            .ok_or("storage plan")?;
        let binding = storage_resource_binding_for_test(
            &plan,
            reserved.budget,
            self.scope.connection_id().as_str(),
            &reserved.runner_container_id,
            &reserved.dind_container_id,
            channel::GUEST_BOOT_ID,
        )
        .map_err(|error| format!("storage binding: {error:?}"))?;
        self.scope
            .bind_storage_resources(reserved.reservation_id, &binding)
            .await
            .map_err(|error| format!("bind resources: {error:?}"))?;
        let jit = self
            .scope
            .claim_runner_jit_for_request(
                reserved.intent_id,
                reserved.reservation_id,
                reserved.request_id,
                &reserved.runner.name,
                self.policy.generation(),
                self.policy.policy_sha256(),
            )
            .await?
            .ok_or("JIT claim")?;
        self.scope.bind_jit_runner(jit, &reserved.runner).await?;
        let metadata = self
            .scope
            .metadata_initialization_ready(reserved.reservation_id)
            .await?
            .ok_or("metadata readiness")?;
        let channel = channel::build(
            &binding,
            &metadata,
            &initialization,
            self.scope.connection_id().as_str(),
            SCALE_SET_ID,
            reserved.request_id,
            &reserved.runner,
        )?;
        Ok(ReadyExecution {
            intent_id: reserved.intent_id,
            channel,
            metadata,
        })
    }

    async fn finish_execution(
        &self,
        reserved: &ReservedExecution,
        ready: ReadyExecution,
    ) -> TestResult<ReadyExecution> {
        let facts = self
            .scope
            .claim_job_facts_publication(reserved.reservation_id)
            .await?
            .ok_or("job-facts claim")?;
        let published =
            crate::launch::bootstrap::JobFactsPublication::for_test(&facts, &ready.channel);
        self.scope
            .record_job_facts_published(&facts, &published)
            .await?;
        let challenge = self
            .scope
            .claim_execution_challenge(reserved.reservation_id, &ready.channel)
            .await?
            .ok_or("challenge claim")?;
        let receipt = ExecutionChallengePublicationReceipt::for_test(
            &challenge,
            &ready.channel,
            &ready.metadata,
            10,
        )?;
        self.scope
            .record_execution_challenge_published(&challenge, &receipt)
            .await?;
        let listener = self
            .scope
            .claim_listener_delivery(reserved.reservation_id)
            .await?
            .ok_or("listener claim")?;
        let delivered = crate::launch::bootstrap::ListenerDeliveryReceipt::for_test(&listener)?;
        self.scope
            .record_listener_delivered(&listener, &delivered)
            .await?;
        self.scope
            .record_scoped_job_started(
                &reserved.request,
                reserved.request_id,
                &reserved.source_metadata,
                &reserved.runner,
                None,
            )
            .await?;
        let source_request = execution_request(&challenge)?;
        let source = AuthorizedExecutionSource::for_test(source_request, &ready.channel)?;
        self.scope
            .record_authorized_execution_source(&source)
            .await?;
        let progress = self.scope.prepare_execution_decision(&source).await?;
        if !matches!(progress, ExecutionProofProgress::DecisionPrepared) {
            return Err("decision was not prepared".into());
        }
        Ok(ready)
    }

    async fn record_request_source(&self, request_id: i64, source: &SourceMetadata) -> TestResult {
        let batch = ParsedBatch {
            message_id: request_id,
            raw_body: String::new(),
            statistics: None,
            jobs: vec![InnerJob {
                kind: InnerKind::Available,
                request_id: Some(request_id),
                runner_id: None,
                runner_name: None,
                result: None,
                job_id: None,
                labels: Vec::new(),
                fields: Vec::new(),
                source: source.clone(),
            }],
        };
        let mut github = GitHub;
        crate::launch::steps::authorize_offer_for_test(
            &self.binding,
            &self.scope,
            &batch,
            request_id,
            &mut github,
        )
        .await?
        .ok_or("source authorization")?;
        Ok(())
    }

    async fn record_resources(
        &self,
        reservation_id: i64,
        intent_id: i64,
        budget: crate::worker::ResourceBudget,
        runner_container_id: &str,
        dind_container_id: &str,
    ) -> TestResult<ObservedStorageInitialization> {
        let metadata = self
            .record_storage_objects(reservation_id, intent_id)
            .await?;
        self.record_storage_network(reservation_id).await?;
        let initialization = self
            .record_initialization(reservation_id, budget, &metadata)
            .await?;
        self.record_bootstrap(
            reservation_id,
            runner_container_id,
            dind_container_id,
            &initialization.held,
        )
        .await?;
        Ok(initialization.observed)
    }

    async fn record_storage_objects(
        &self,
        reservation_id: i64,
        intent_id: i64,
    ) -> TestResult<VerifiedCreatedStorageObject> {
        let mut metadata = None;
        for role in [
            StorageRole::SharedRun,
            StorageRole::RunnerHome,
            StorageRole::RunnerWork,
            StorageRole::DindData,
            StorageRole::EngineMetadata,
        ] {
            let claim = self
                .scope
                .claim_storage_object_create(reservation_id, role)
                .await?
                .ok_or("storage object claim")?;
            let proof = VerifiedCreatedStorageObject::for_test(
                reservation_id,
                intent_id,
                ENGINE_ID,
                ROOT_DIGEST,
                role,
                claim.docker_name(),
            );
            self.scope
                .record_storage_object_created(&claim, &proof)
                .await?;
            if role == StorageRole::EngineMetadata {
                metadata = Some(proof);
            }
        }
        metadata.ok_or_else(|| "metadata object".into())
    }

    async fn record_storage_network(&self, reservation_id: i64) -> TestResult {
        let network = self
            .scope
            .claim_storage_network_create(reservation_id)
            .await?
            .ok_or("network claim")?;
        let proof =
            VerifiedStorageNetworkCreated::for_test(&network, &format!("e{reservation_id:063x}"));
        self.scope
            .record_storage_network_created(&network, &proof)
            .await?;
        Ok(())
    }

    async fn record_initialization(
        &self,
        reservation_id: i64,
        budget: crate::worker::ResourceBudget,
        metadata: &VerifiedCreatedStorageObject,
    ) -> TestResult<InitializationRecord> {
        let image = StorageInitializationImage::for_test(
            IMAGE_ID,
            &"1".repeat(40),
            RunnerPlatform::LinuxAmd64,
        );
        let limits = StorageInitializationLimits::from_reserved_budget(budget, 500, 64 << 20, 16)?;
        let claim = self
            .scope
            .claim_storage_initialization_v2(reservation_id, &image, limits, metadata)
            .await?
            .ok_or("initialization claim")?;
        self.scope
            .record_storage_initializer_create_dispatched(&claim)
            .await?;
        self.scope
            .record_storage_initializer_create_response_received(&claim)
            .await?;
        let helper_id = format!("e{reservation_id:063x}");
        let response = StorageInitializerCreateResponse::after_create_response(&claim, &helper_id);
        self.scope
            .record_storage_initializer_create_response(&claim, &response)
            .await?;
        let created = VerifiedStorageInitializerCreated::from_inspection(&claim, &helper_id);
        self.scope
            .record_storage_initializer_created(&claim, &created)
            .await?;
        let start = self
            .scope
            .claim_storage_initializer_start(reservation_id)
            .await?
            .ok_or("initialization start claim")?;
        let started = VerifiedStorageInitializerStarted::from_inspection(&start, &helper_id);
        self.scope
            .record_storage_initializer_started(&start, &started)
            .await?;
        let observed = parse_ready(
            start.operation_key(),
            ready_json(start.operation_key()).as_bytes(),
        )?;
        let result = VerifiedStorageInitializerResult::after_validated_result(&start, &observed)?;
        self.scope
            .record_storage_initializer_result_v2(&start, &observed, &result)
            .await?;
        let awaiting = VerifiedStorageInitializerAwaitingHandoff::after_ready(
            self.scope.connection_id().as_str(),
            &start,
            &started,
            &result,
        )?;
        let held = self
            .scope
            .record_storage_initializer_ready_held(&start, &awaiting)
            .await?;
        Ok(InitializationRecord { observed, held })
    }

    async fn record_bootstrap(
        &self,
        reservation_id: i64,
        runner_container_id: &str,
        dind_container_id: &str,
        held: &VerifiedMetadataInitializationHandoff,
    ) -> TestResult {
        for (role, container_id) in [
            (BootstrapContainerRole::Runner, runner_container_id),
            (BootstrapContainerRole::Dind, dind_container_id),
        ] {
            let claim = self
                .scope
                .claim_bootstrap_container_create(reservation_id, role)
                .await?
                .ok_or("container create claim")?;
            let proof = VerifiedBootstrapContainerCreated::for_test(&claim, container_id);
            self.scope
                .record_bootstrap_container_created(&claim, &proof)
                .await?;
        }
        let start = self
            .scope
            .claim_bootstrap_start(reservation_id)
            .await?
            .ok_or("bootstrap start claim")?;
        let started = BootstrapStartReceipt::for_test(&start);
        self.scope
            .record_bootstrap_started(&start, &started)
            .await?;
        let mounts = VerifiedBootstrapMountHandoff::for_test(held, &start);
        self.scope
            .record_storage_initializer_pair_mounted(held, &mounts)
            .await?;
        let removal = self
            .scope
            .claim_storage_initializer_removal(reservation_id)
            .await?
            .ok_or("initialization removal claim")?;
        let removed = VerifiedStorageInitializerRemoved::for_test(&removal);
        self.scope
            .record_storage_initializer_removed(&removal, &removed)
            .await?;
        Ok(())
    }
}

fn acquired_reservation(reserved: &RequestPhysicalReservationResult) -> TestResult<(i64, i64)> {
    match reserved {
        RequestPhysicalReservationResult::AcquireClaimed {
            reservation_id,
            intent_id,
        } => Ok((*reservation_id, *intent_id)),
        RequestPhysicalReservationResult::Existing {} => Err("reservation already existed".into()),
        RequestPhysicalReservationResult::AtCapacity => {
            Err("reservation capacity was exhausted".into())
        }
        RequestPhysicalReservationResult::ReconcileRequired {} => {
            Err("reservation reconciliation was required".into())
        }
    }
}

struct GitHub;

impl Transport for GitHub {
    fn exchange(&mut self, request: &SessionRequest) -> Result<Exchange, TransportFail> {
        let body = if request.path.ends_with("/repos/owner/repo/actions/runs/1") {
            assert_eq!(request.method, Method::Get);
            RUN
        } else if request
            .path
            .ends_with("/repos/owner/repo/actions/workflows/9")
        {
            assert_eq!(request.method, Method::Get);
            WORKFLOW
        } else {
            return Ok(Exchange {
                status: 404,
                body: b"{}".to_vec(),
            });
        };
        Ok(Exchange {
            status: 200,
            body: body.as_bytes().to_vec(),
        })
    }
}

const RUN: &str = r#"{"id":1,"event":"push","path":".github/workflows/ci.yml","head_branch":"main","head_sha":"1111111111111111111111111111111111111111","workflow_id":9,"run_attempt":1,"repository":{"id":42,"name":"repo","full_name":"owner/repo","private":true,"owner":{"login":"owner"}}}"#;
const WORKFLOW: &str = r#"{"id":9,"path":".github/workflows/ci.yml"}"#;

fn source_metadata() -> SourceMetadata {
    SourceMetadata {
        owner_name: Some("owner".to_owned()),
        repository_name: Some("repo".to_owned()),
        job_workflow_ref: Some("owner/repo/.github/workflows/ci.yml@refs/heads/main".to_owned()),
        workflow_run_id: Some(1),
        event_name: Some("push".to_owned()),
    }
}

fn execution_request(
    challenge: &crate::journal::execution_authorization::ExecutionChallengePublicationClaim,
) -> TestResult<ExecutionSourceRequest> {
    let json = format!(
        r#"{{"schema_version":1,"challenge":"{}","reservation_id":{},"intent_id":{},"repository_id":42,"repository_name":"owner/repo","event_name":"push","event_ref":"refs/heads/main","tested_sha":"{}","run_id":1,"run_attempt":1,"job_key":"build","workflow_ref":"owner/repo/.github/workflows/ci.yml@refs/heads/main","workflow_sha":"{}","base_ref":null,"base_sha":null,"head_ref":null,"head_sha":null,"pull_request_number":null}}"#,
        challenge.challenge(),
        challenge.reservation_id(),
        challenge.operation_id(),
        "1".repeat(40),
        "1".repeat(40),
    );
    Ok(ExecutionSourceRequest::parse(json.as_bytes())?)
}

fn storage_profile() -> TestResult<StorageProfile> {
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
                4_096,
                0,
                0,
            )?);
        }
        roles.push(StorageRoleLimit::new(
            role,
            pool,
            medium,
            64 << 20,
            4_096,
            if disk { 0 } else { 64 << 20 },
        )?);
    }
    let work = roles
        .iter()
        .find(|role| role.role() == StorageRole::RunnerWork)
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

fn ready_json(operation_id: &str) -> String {
    let home = directory(&InitDirectory {
        target: "/velnor/init/home",
        mount_id: 10,
        parent_mount_id: 1,
        device: (0, 1),
        inode: 10,
        uid: 1_000,
        mode: 0o755,
    });
    let work = directory(&InitDirectory {
        target: "/velnor/init/work",
        mount_id: 20,
        parent_mount_id: 1,
        device: (0, 2),
        inode: 20,
        uid: 1_000,
        mode: 0o755,
    });
    let metadata = directory(&InitDirectory {
        target: "/velnor/init/metadata",
        mount_id: 30,
        parent_mount_id: 1,
        device: (254, 1),
        inode: 30,
        uid: 0,
        mode: 0o555,
    });
    let runtime = directory(&InitDirectory {
        target: "/velnor/init/metadata/runtime-identity",
        mount_id: 30,
        parent_mount_id: 30,
        device: (254, 1),
        inode: 301,
        uid: 0,
        mode: 0o555,
    });
    let facts = directory(&InitDirectory {
        target: "/velnor/init/metadata/job-facts",
        mount_id: 30,
        parent_mount_id: 30,
        device: (254, 1),
        inode: 302,
        uid: 0,
        mode: 0o555,
    });
    let source = directory(&InitDirectory {
        target: "/velnor/init/metadata/source-proof",
        mount_id: 30,
        parent_mount_id: 30,
        device: (254, 1),
        inode: 303,
        uid: 0,
        mode: 0o755,
    });
    let control = directory(&InitDirectory {
        target: "/velnor/init/metadata/source-proof/control",
        mount_id: 30,
        parent_mount_id: 30,
        device: (254, 1),
        inode: 304,
        uid: 0,
        mode: 0o555,
    });
    let inbox = directory(&InitDirectory {
        target: "/velnor/init/home/source-proof/inbox",
        mount_id: 10,
        parent_mount_id: 10,
        device: (0, 1),
        inode: 104,
        uid: 1_000,
        mode: 0o700,
    });
    format!(
        "{{\"schema\":2,\"operation_id\":\"{operation_id}\",\"home\":{home},\"work\":{work},\"metadata\":{metadata},\"runtime_identity\":{runtime},\"job_facts\":{facts},\"source_proof\":{source},\"control\":{control},\"inbox\":{inbox}}}\n"
    )
}

struct InitDirectory {
    target: &'static str,
    mount_id: u64,
    parent_mount_id: u64,
    device: (u32, u32),
    inode: u64,
    uid: u32,
    mode: u32,
}

fn directory(directory: &InitDirectory) -> String {
    format!(
        "{{\"target\":\"{}\",\"mount_id\":{},\"parent_mount_id\":{},\"device_major\":{},\"device_minor\":{},\"inode\":{},\"uid\":{},\"gid\":{},\"mode\":{}}}",
        directory.target,
        directory.mount_id,
        directory.parent_mount_id,
        directory.device.0,
        directory.device.1,
        directory.inode,
        directory.uid,
        directory.uid,
        directory.mode
    )
}
