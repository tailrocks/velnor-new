// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_runner_github::{
    Exchange, Method, SessionRequest, SourceMetadata, Transport, TransportFail,
};

use crate::journal::{
    RequestPhysicalReservationResult, StorageInodePolicy, StorageMedium, StoragePoolLimit,
    StorageProfile, StorageRole, StorageRoleLimit,
};
use crate::launch::execution_authorization::ExecutionSourceRequest;

use super::super::TestResult;

pub(super) fn acquired_reservation(
    reserved: &RequestPhysicalReservationResult,
) -> TestResult<(i64, i64)> {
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

pub(super) struct GitHub;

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

pub(super) fn source_metadata() -> SourceMetadata {
    SourceMetadata {
        owner_name: Some("owner".to_owned()),
        repository_name: Some("repo".to_owned()),
        job_workflow_ref: Some("owner/repo/.github/workflows/ci.yml@refs/heads/main".to_owned()),
        workflow_run_id: Some(1),
        event_name: Some("push".to_owned()),
    }
}

pub(super) fn execution_request(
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

pub(super) fn storage_profile() -> TestResult<StorageProfile> {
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

pub(super) fn ready_json(operation_id: &str) -> String {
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
