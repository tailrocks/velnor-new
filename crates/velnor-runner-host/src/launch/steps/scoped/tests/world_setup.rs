// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use bollard::models::SystemInfo;
use sha2::{Digest, Sha256};
use velnor_runner_github::{InnerJob, InnerKind, ParsedBatch, SourceMetadata};

use crate::config::ApprovedJobAuthorityPolicy;
use crate::journal::{
    ConnectionJournal, Journal, StorageInodePolicy, StorageMedium, StoragePoolLimit,
    StorageProfile, StorageRole, StorageRoleLimit,
};

use super::TestResult;
use super::world::ENGINE_ID;

pub(super) fn batch(request_id: i64, assigned: bool) -> ParsedBatch {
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
            request_id: Some(request_id),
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

pub(super) fn system_info() -> SystemInfo {
    SystemInfo {
        id: Some(ENGINE_ID.to_owned()),
        docker_root_dir: Some("/var/lib/docker".to_owned()),
        os_type: Some("linux".to_owned()),
        architecture: Some("x86_64".to_owned()),
        ..SystemInfo::default()
    }
}

pub(super) async fn authority(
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

pub(super) fn profile() -> TestResult<StorageProfile> {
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
