// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use bollard::models::{ContainerInspectResponse, ContainerStateStatusEnum};
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};

use super::{RecoveryContext, RecoveryState, recover_container};
use crate::journal::{Journal, ProbePhase};
use crate::launch::bootstrap::unbound_pair_fixtures::seed;
use crate::launch::resource_probe::lifecycle::Deadline;
use crate::launch::resource_probe::projection::DockerRoot;
use crate::launch::resource_probe::publication::test_support::{
    CONTAINER_ID, ENGINE_ID, OPERATION_ID, ROOT_PATH, TestResult, VOLUME_MOUNTPOINT, VOLUME_NAME,
    projection, response,
};

struct Fixture {
    state: Arc<Mutex<FixtureState>>,
}

struct FixtureState {
    inspection: ContainerInspectResponse,
    present: bool,
    requests: Vec<String>,
}

impl Fixture {
    fn start(socket: &Path, inspection: ContainerInspectResponse) -> TestResult<Self> {
        let listener = UnixListener::bind(socket)?;
        let fixture = Self {
            state: Arc::new(Mutex::new(FixtureState {
                inspection,
                present: true,
                requests: Vec::new(),
            })),
        };
        let state = Arc::clone(&fixture.state);
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let state = Arc::clone(&state);
                tokio::spawn(async move {
                    drop(serve(stream, &state).await);
                });
            }
        });
        Ok(fixture)
    }

    fn present(&self) -> bool {
        lock(&self.state).present
    }

    fn requests(&self) -> Vec<String> {
        lock(&self.state).requests.clone()
    }
}

fn lock(state: &Mutex<FixtureState>) -> MutexGuard<'_, FixtureState> {
    state.lock().unwrap_or_else(PoisonError::into_inner)
}

async fn serve(mut stream: UnixStream, state: &Mutex<FixtureState>) -> TestResult<()> {
    let mut request = Vec::new();
    let mut chunk = [0_u8; 1024];
    while !request.windows(4).any(|window| window == b"\r\n\r\n") {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Err("request closed before headers".into());
        }
        request.extend_from_slice(&chunk[..read]);
    }
    let head = String::from_utf8_lossy(&request);
    let mut words = head.split_whitespace();
    let method = words.next().unwrap_or_default().to_owned();
    let target = words.next().unwrap_or_default().to_owned();
    let route = target
        .split_once('?')
        .map_or(target.as_str(), |(route, _)| route);
    let route = unversioned(route);
    let request_name = format!("{method} {route}");
    let (status, body) = {
        let mut state = lock(state);
        state.requests.push(request_name);
        if method == "GET" && route == "/info" {
            (
                200,
                json!({"ID": ENGINE_ID, "DockerRootDir": ROOT_PATH, "OSType": "linux", "Architecture": "x86_64"}),
            )
        } else if method == "GET" && route == format!("/containers/{CONTAINER_ID}/json") {
            if state.present {
                (200, serde_json::to_value(&state.inspection)?)
            } else {
                (404, json!({"message": "absent"}))
            }
        } else if method == "DELETE" && route == format!("/containers/{CONTAINER_ID}") {
            state.present = false;
            (204, Value::Null)
        } else {
            (404, json!({"message": "unsupported"}))
        }
    };
    let body = if body.is_null() {
        String::new()
    } else {
        body.to_string()
    };
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body.as_bytes()).await?;
    stream.shutdown().await?;
    Ok(())
}

fn unversioned(route: &str) -> &str {
    let Some((prefix, suffix)) = route
        .strip_prefix('/')
        .and_then(|path| path.split_once('/'))
    else {
        return route;
    };
    if prefix.strip_prefix('v').is_some_and(|version| {
        version.contains('.')
            && version
                .chars()
                .all(|value| value.is_ascii_digit() || value == '.')
    }) {
        &route[route.len() - suffix.len() - 1..]
    } else {
        route
    }
}

async fn journal_with_publication(
    directory: &Path,
    phase: ProbePhase,
    projection_digest: &str,
    instance_id: &str,
    root_digest: &str,
) -> TestResult<Journal> {
    let journal = Journal::open(&directory.join("journal.db")).await?;
    journal.bind_engine(ENGINE_ID).await?;
    let operation_name = format!("velnor-execution-publication-{OPERATION_ID}");
    let lease_state = if phase == ProbePhase::ContainerCreated {
        "active"
    } else {
        "uncertain"
    };
    seed::unguarded(
        &journal,
        &[
            format!("INSERT INTO host_operation_leases (singleton, operation_id, engine_id, docker_root_digest, operation_name, container_id, cpu_millicores, memory_bytes, state) VALUES (1, '{OPERATION_ID}', '{ENGINE_ID}', '{root_digest}', '{operation_name}', '{CONTAINER_ID}', 100, 134217728, '{lease_state}')"),
            format!("INSERT INTO resource_probe_operations (operation_id, instance_id, engine_id, docker_root_digest, source_revision, runtime_image_id, image_binding_digest, operation_name, role, projection_digest, phase, helper_role, probe_purpose, request_sha256, request_context, container_id) VALUES ('{OPERATION_ID}', '{instance_id}', '{ENGINE_ID}', '{root_digest}', '{}', 'sha256:{}', '{}', '{operation_name}', 'resource-probe', '{projection_digest}', '{}', 'execution-publication', 'none', NULL, NULL, '{CONTAINER_ID}')", "2".repeat(40), "3".repeat(64), "4".repeat(64), phase.as_str()),
        ],
    )
    .await?;
    Ok(journal)
}

async fn recover_with_status(
    status: ContainerStateStatusEnum,
    phase: ProbePhase,
) -> TestResult<()> {
    let directory = tempfile::tempdir()?;
    let socket = directory.path().join("docker.sock");
    let projection = projection()?;
    let inspection = response(
        &projection,
        status,
        status == ContainerStateStatusEnum::RUNNING,
        0,
        false,
    );
    let fixture = Fixture::start(&socket, inspection)?;
    let root = DockerRoot::parse(ROOT_PATH)?;
    let journal = journal_with_publication(
        directory.path(),
        phase,
        &projection.digest,
        &projection.instance_id,
        root.digest(),
    )
    .await?;
    let docker = crate::docker_client::connect_unix(&socket.to_string_lossy())?;
    let row = journal.leased_probe().await?.ok_or("publication row")?;
    let deadline = Deadline::new();
    let context = RecoveryContext {
        docker: &docker,
        journal: &journal,
        deadline: &deadline,
        row: &row,
    };
    let state = RecoveryState {
        projection,
        volume_name: VOLUME_NAME.to_owned(),
        volume_mountpoint: VOLUME_MOUNTPOINT.to_owned(),
    };
    let outcome = recover_container(&context, &state, CONTAINER_ID).await;
    if status == ContainerStateStatusEnum::STOPPED {
        outcome?;
        assert!(!fixture.present());
        assert!(journal.leased_probe().await?.is_none());
        assert!(
            fixture
                .requests()
                .contains(&format!("DELETE /containers/{CONTAINER_ID}"))
        );
    } else {
        assert!(outcome.is_err());
        assert!(fixture.present());
        assert_eq!(
            journal
                .leased_probe()
                .await?
                .ok_or("quarantined row")?
                .phase,
            ProbePhase::Quarantined
        );
        assert!(
            !fixture
                .requests()
                .contains(&format!("DELETE /containers/{CONTAINER_ID}"))
        );
    }
    Ok(())
}

#[tokio::test(flavor = "multi_thread")]
async fn stopped_publication_recovery_removes_and_retires_the_external_container() -> TestResult<()>
{
    Box::pin(recover_with_status(
        ContainerStateStatusEnum::STOPPED,
        ProbePhase::StopRequested,
    ))
    .await
}

#[tokio::test(flavor = "multi_thread")]
async fn nonterminal_publication_recovery_is_quarantined_without_removal() -> TestResult<()> {
    Box::pin(recover_with_status(
        ContainerStateStatusEnum::RUNNING,
        ProbePhase::ContainerCreated,
    ))
    .await
}
