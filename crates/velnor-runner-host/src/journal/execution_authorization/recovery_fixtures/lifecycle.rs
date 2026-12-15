// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::{InnerJob, InnerKind, ParsedBatch, RunnerReference, SourceMetadata};

use crate::config::{ApprovedJobAuthorityPolicy, HostConfig, RepositoryConnection};
use crate::journal::execution_authorization::ExecutionProofProgress;
use crate::journal::{
    AssignedAcquireResult, AssignmentIdentity, AssignmentKey, CapacityLimits, ConnectionJournal,
    CreatedScaleSetResponse, Journal, OperationalCapacityLimits, ReservationRequest,
    ScaleSetCreateRequest, StorageProfile, VerifiedMetadataInitialization,
    VerifiedMetadataInitializationHandoff,
};
use crate::launch::bootstrap::{StorageObservationFixture, storage_resource_binding_for_test};
use crate::launch::execution_authorization::{
    LiveSourceVerification, verify_live_source_with_transport,
};
use crate::launch::permit_for_test_with_sample;
use crate::worker::execution_authorization::{
    ExecutionChallengePublicationReceipt, VerifiedProofChannelBinding,
};
use crate::worker::storage_initialization::{
    ObservedStorageInitialization, VerifiedStorageInitializationReady,
};

use super::{TestResult, channel};

pub(super) const ENGINE_ID: &str = "01234567-89ab-cdef-0123-456789abcdef";
pub(super) const ROOT_DIGEST: &str =
    "8e6e63369fac77108c139089d93aab24c21d5e048d58c66cee440febed124ab2";
const SCALE_SET_ID: i64 = 7;
const IMAGE_ID: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";

pub(super) struct Fixture {
    scope: ConnectionJournal,
    binding: RepositoryConnection,
    profile: StorageProfile,
    policy: ApprovedJobAuthorityPolicy,
    github: GitHub,
}

pub(super) struct ReadyExecution {
    pub(super) intent_id: i64,
    pub(super) channel: VerifiedProofChannelBinding,
    pub(super) metadata: VerifiedMetadataInitialization,
    storage: VerifiedStorageInitializationReady,
}

struct InitializationRecord {
    claim: crate::journal::StorageInitializationClaim,
    observed: ObservedStorageInitialization,
    held: VerifiedMetadataInitializationHandoff,
}

struct ReservedExecution {
    request: AssignmentIdentity,
    request_id: i64,
    reservation_id: i64,
    intent_id: i64,
    runner: RunnerReference,
    runner_container_id: String,
    dind_container_id: String,
    source_metadata: SourceMetadata,
    observation: StorageObservationFixture,
}

impl Fixture {
    pub(super) const fn scope(&self) -> &ConnectionJournal {
        &self.scope
    }

    pub(super) async fn new(journal: &Journal, config: &HostConfig) -> TestResult<Self> {
        Self::new_with_workflow(journal, config, WorkflowContent::Approved).await
    }

    pub(super) async fn new_with_workflow(
        journal: &Journal,
        config: &HostConfig,
        content: WorkflowContent,
    ) -> TestResult<Self> {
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
            github: GitHub::new(content),
        })
    }

    pub(super) async fn prepare_execution(
        &mut self,
        request_id: i64,
    ) -> TestResult<ReadyExecution> {
        let reserved = self.reserve_execution(request_id).await?;
        let ready = self.bind_execution(&reserved).await?;
        self.finish_execution(&reserved, ready).await
    }

    async fn reserve_execution(&mut self, request_id: i64) -> TestResult<ReservedExecution> {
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
        let observation = StorageObservationFixture::for_test(ENGINE_ID, ROOT_DIGEST, &permit)?;
        let budget = observation.budget;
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
            runner: RunnerReference {
                id: request_id + 1_000,
                name: format!("v{nonce}"),
                runner_scale_set_id: SCALE_SET_ID,
            },
            runner_container_id: format!("c{request_id:063x}"),
            dind_container_id: format!("d{request_id:063x}"),
            source_metadata,
            observation,
        })
    }

    async fn bind_execution(&self, reserved: &ReservedExecution) -> TestResult<ReadyExecution> {
        let initialization = self
            .record_resources(
                reserved.reservation_id,
                reserved.intent_id,
                &reserved.observation,
                &reserved.runner.name,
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
            &self.scope,
            &reserved.observation,
            &reserved.runner_container_id,
            &reserved.dind_container_id,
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
            &initialization.observed,
            self.scope.connection_id().as_str(),
            SCALE_SET_ID,
            reserved.request_id,
            &reserved.runner,
        )?;
        let storage_metadata = self
            .scope
            .metadata_initialization_ready(reserved.reservation_id)
            .await?
            .ok_or("storage metadata readiness")?;
        let storage = VerifiedStorageInitializationReady::for_test(
            &initialization.claim,
            &initialization.held,
            initialization.observed.clone(),
            storage_metadata,
        )?;
        Ok(ReadyExecution {
            intent_id: reserved.intent_id,
            channel,
            metadata,
            storage,
        })
    }

    async fn finish_execution(
        &mut self,
        reserved: &ReservedExecution,
        ready: ReadyExecution,
    ) -> TestResult<ReadyExecution> {
        let facts = self
            .scope
            .claim_job_facts_publication(reserved.reservation_id)
            .await?
            .ok_or("job-facts claim")?;
        let published = crate::launch::job_facts_publication_for_test(
            &self.scope,
            &facts,
            &ready.storage,
            &ready.channel,
            &self.binding,
            b"{\"image\":\"fixture\"}",
        )
        .await
        .map_err(|error| format!("job-facts publication: {error:?}"))?;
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
        let native = self
            .scope
            .native_started_source_context(&source_request, &ready.channel)
            .await?;
        let source = verify_live_source_with_transport(
            LiveSourceVerification {
                connection: &self.binding,
                policy: &self.policy,
                request: &source_request,
                channel: &ready.channel,
                native: &native,
                token: "token",
                deadline: std::time::Instant::now() + std::time::Duration::from_secs(30),
            },
            &mut self.github,
        )?;
        self.scope
            .record_authorized_execution_source(&source)
            .await?;
        let progress = self.scope.prepare_execution_decision(&source).await?;
        if !matches!(progress, ExecutionProofProgress::DecisionPrepared) {
            return Err("decision was not prepared".into());
        }
        Ok(ready)
    }

    async fn record_request_source(
        &mut self,
        request_id: i64,
        source: &SourceMetadata,
    ) -> TestResult {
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
        crate::launch::steps::authorize_offer_for_test(
            &self.binding,
            &self.scope,
            &batch,
            request_id,
            &mut self.github,
        )
        .await?
        .ok_or("source authorization")?;
        Ok(())
    }
}

#[path = "lifecycle/github.rs"]
mod github;
#[path = "lifecycle/resources.rs"]
mod resources;
#[path = "lifecycle/support.rs"]
mod support;

use github::GitHub;
pub(crate) use github::WorkflowContent;
use support::{acquired_reservation, execution_request, source_metadata, storage_profile};
