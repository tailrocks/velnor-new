// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[path = "recovery_fixtures/channel.rs"]
mod channel;
#[path = "recovery_fixtures/lifecycle.rs"]
mod lifecycle;

pub(crate) use lifecycle::WorkflowContent;
use lifecycle::{ROOT_DIGEST, ReadyExecution};

use crate::config::HostConfig;
use crate::journal::{ExecutionPublicationParent, ExecutionPublicationSeed, Journal, ProbePhase};
use crate::launch::VerifiedExecutionPublicationCleanup;
use crate::worker::execution_authorization::ExecutionDecisionDeliveryReceipt;

pub(super) const INODE: i64 = 11;

type TestResult<T = ()> = Result<T, Box<dyn std::error::Error>>;

#[derive(Clone, Copy)]
enum Delivery {
    Prepared,
    Requested,
    Uncertain,
    Delivered,
}

#[derive(Clone, Copy)]
pub(super) struct Decision {
    delivery: Delivery,
    phase: Option<&'static str>,
}

impl Decision {
    pub(super) const fn prepared() -> Self {
        Self {
            delivery: Delivery::Prepared,
            phase: None,
        }
    }

    pub(super) const fn requested() -> Self {
        Self {
            delivery: Delivery::Requested,
            phase: None,
        }
    }

    pub(super) const fn uncertain(phase: Option<&'static str>) -> Self {
        Self {
            delivery: Delivery::Uncertain,
            phase,
        }
    }

    pub(super) const fn delivered() -> Self {
        Self {
            delivery: Delivery::Delivered,
            phase: None,
        }
    }
}

pub(super) async fn seed(
    journal: &Journal,
    config: &HostConfig,
    decisions: &[Decision],
) -> TestResult<Vec<i64>> {
    let mut fixture = lifecycle::Fixture::new(journal, config).await?;
    let mut intent_ids = Vec::with_capacity(decisions.len());
    for (index, decision) in decisions.iter().enumerate() {
        let request_id = i64::try_from(index + 1)?;
        let ready = fixture.prepare_execution(request_id).await?;
        let intent_id = ready.intent_id;
        match decision.delivery {
            Delivery::Prepared => {}
            Delivery::Requested | Delivery::Uncertain | Delivery::Delivered => {
                let claim = fixture
                    .scope()
                    .claim_execution_decision_delivery(intent_id)
                    .await?
                    .ok_or("decision delivery claim")?;
                match decision.delivery {
                    Delivery::Requested => {}
                    Delivery::Delivered => {
                        let receipt = ExecutionDecisionDeliveryReceipt::for_test(
                            &claim,
                            &ready.channel,
                            &ready.metadata,
                            INODE as u64,
                        )?;
                        fixture
                            .scope()
                            .record_execution_decision_delivered(&claim, &receipt)
                            .await?;
                    }
                    Delivery::Uncertain => {
                        if let Some(phase) = decision.phase {
                            publish(journal, &ready, &claim, ProbePhase::parse(phase)?).await?;
                        }
                        fixture
                            .scope()
                            .mark_execution_decision_uncertain(&claim)
                            .await?;
                    }
                    Delivery::Prepared => unreachable!(),
                }
            }
        }
        intent_ids.push(intent_id);
    }
    Ok(intent_ids)
}

pub(super) async fn prepare_with_workflow(
    journal: &Journal,
    config: &HostConfig,
    content: WorkflowContent,
) -> TestResult {
    let mut fixture = lifecycle::Fixture::new_with_workflow(journal, config, content).await?;
    drop(fixture.prepare_execution(1).await?);
    Ok(())
}

struct Publication {
    operation_id: String,
    container_id: String,
}

async fn publish(
    journal: &Journal,
    ready: &ReadyExecution,
    claim: &crate::journal::execution_authorization::ExecutionDecisionDeliveryClaim,
    target: ProbePhase,
) -> TestResult {
    let publication = prepare_publication(journal, ready, claim).await?;
    if target == ProbePhase::Aborted {
        return journal
            .abort_prepared_execution_publication(&publication.operation_id)
            .await
            .map_err(Into::into);
    }
    if advance_common_prefix(journal, &publication, target).await? {
        return Ok(());
    }
    advance_after_started(journal, claim, &publication, target).await
}

async fn prepare_publication(
    journal: &Journal,
    ready: &ReadyExecution,
    claim: &crate::journal::execution_authorization::ExecutionDecisionDeliveryClaim,
) -> TestResult<Publication> {
    let operation_id = format!("{:032x}", ready.intent_id + 10_000);
    let parent =
        ExecutionPublicationParent::decision(claim, &ready.metadata, channel::GUEST_BOOT_ID)?;
    let seed = ExecutionPublicationSeed {
        operation_id: operation_id.clone(),
        instance_id: journal.instance_id().await?,
        engine_id: claim.engine_id().to_owned(),
        docker_root_digest: ROOT_DIGEST.to_owned(),
        source_revision: "1".repeat(40),
        runtime_image_id: format!("sha256:{}", "2".repeat(64)),
        image_binding_digest: "3".repeat(64),
        projection_digest: "4".repeat(64),
        recovery_projection_json: format!(
            "{{\"schema_version\":2,\"operation_id\":\"{operation_id}\",\"parent_kind\":\"decision\"}}"
        ),
        parent,
    }
    .into_context(&ready.metadata)?;
    journal.prepare_execution_publication(seed).await?;
    Ok(Publication {
        operation_id,
        container_id: format!("a{:063x}", ready.intent_id),
    })
}

async fn advance_common_prefix(
    journal: &Journal,
    publication: &Publication,
    target: ProbePhase,
) -> TestResult<bool> {
    let mut current = ProbePhase::Prepared;
    for next in [
        ProbePhase::CreateRequested,
        ProbePhase::ContainerCreated,
        ProbePhase::StartRequested,
        ProbePhase::Started,
    ] {
        if current == target {
            return Ok(true);
        }
        if next == ProbePhase::ContainerCreated {
            journal
                .bind_execution_publication_container(
                    &publication.operation_id,
                    &publication.container_id,
                )
                .await?;
        } else {
            journal
                .transition_execution_publication(&publication.operation_id, current, next)
                .await?;
        }
        current = next;
    }
    Ok(false)
}

async fn advance_after_started(
    journal: &Journal,
    claim: &crate::journal::execution_authorization::ExecutionDecisionDeliveryClaim,
    publication: &Publication,
    target: ProbePhase,
) -> TestResult {
    match target {
        ProbePhase::Started => {}
        ProbePhase::StopRequested | ProbePhase::RemoveRequested | ProbePhase::Removed => {
            journal
                .transition_execution_publication(
                    &publication.operation_id,
                    ProbePhase::Started,
                    if target == ProbePhase::StopRequested {
                        ProbePhase::StopRequested
                    } else {
                        ProbePhase::RemoveRequested
                    },
                )
                .await?;
            if target == ProbePhase::Removed {
                retire_publication(journal, claim, publication).await?;
            }
        }
        ProbePhase::Quarantined => {
            journal
                .quarantine_execution_publication(&publication.operation_id, ProbePhase::Started)
                .await?;
        }
        _ => advance_wait_phases(journal, publication, target).await?,
    }
    Ok(())
}

async fn retire_publication(
    journal: &Journal,
    claim: &crate::journal::execution_authorization::ExecutionDecisionDeliveryClaim,
    publication: &Publication,
) -> TestResult {
    let cleanup = VerifiedExecutionPublicationCleanup::for_test(
        &publication.operation_id,
        claim.engine_id(),
        ROOT_DIGEST,
        &publication.container_id,
    );
    journal.retire_execution_publication(cleanup).await?;
    Ok(())
}

async fn advance_wait_phases(
    journal: &Journal,
    publication: &Publication,
    target: ProbePhase,
) -> TestResult {
    let mut current = ProbePhase::Started;
    for next in [
        ProbePhase::WaitRequested,
        ProbePhase::Waited,
        ProbePhase::LogsRequested,
        ProbePhase::OutputObserved,
    ] {
        journal
            .transition_execution_publication(&publication.operation_id, current, next)
            .await?;
        current = next;
        if current == target {
            return Ok(());
        }
    }
    Err("publication phase was not reached".into())
}
