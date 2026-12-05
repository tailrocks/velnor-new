// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{collections::BTreeMap, path::PathBuf, sync::Arc, time::Instant};

use bollard::models::SystemInfo;
use tempfile::TempDir;

use super::super::{ControllerLoop, readiness, startup};
use crate::{
    config::{HostConfig, RepositoryConnection, build_job_authority_policy_json},
    connect::SetOwnership,
    controller_ipc::ControlServer,
    docker_client::connect_unix,
    host_controller::loop_driver::{
        state::{AdminRefreshSchedule, PreparedConnection, PreparedSetup},
        supervision::LocalWorkerHealthSupervisor,
    },
    journal::{EngineContext, Journal},
    launch::{
        ImageAuthority, SelectedEngineContext, VerifiedWorkerImages,
        scoped_runtime::RunnerReadyRegistry,
    },
    scale_set::EnsuredSet,
    worker::guest_image::write_guest_image,
};

#[path = "fixture/inventory.rs"]
mod inventory;

pub(super) type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

const ENGINE_ID: &str = "engine-handover-test";
const IMAGE: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

struct Profile {
    repository_id: i64,
    repository: &'static str,
    scale_set: &'static str,
}

fn profile(connection_id: &str) -> Profile {
    match connection_id {
        "conn-held" | "conn-removed" => Profile {
            repository_id: 43,
            repository: "tailrocks/velnor-other",
            scale_set: "ubuntu-26.10-arm-scale-set",
        },
        _ => Profile {
            repository_id: 42,
            repository: "tailrocks/velnor-lab",
            scale_set: "ubuntu-26.04-arm-scale-set",
        },
    }
}

fn connection_lines(connection_id: &str) -> String {
    let Profile {
        repository_id,
        repository,
        scale_set,
    } = profile(connection_id);
    let head = repository_id + 1;
    format!(
        "[[connections]]\n\
         connection_id = \"{connection_id}\"\n\
         repository_id = {repository_id}\n\
         repository = \"{repository}\"\n\
         credential_ref = \"keychain:com.tailrocks.velnor.host/{connection_id}\"\n\
         [connections.scale_set]\n\
         name = \"{scale_set}\"\n\
         labels = [\"velnor\", \"{scale_set}\"]\n\
         [connections.source_policy]\n\
         mode = \"branch_restricted\"\n\
         branches = [\"main\"]\n\
         tag_prefixes = []\n\
         events = [\"push\", \"pull_request\"]\n\
         pull_request_rules = [{{ base_repository_id = {repository_id}, base_branch = \"main\", head_repository_id = {repository_id}, head_branch = \"feature\" }}, {{ base_repository_id = {repository_id}, base_branch = \"main\", head_repository_id = {head}, head_branch = \"feature\" }}]\n"
    )
}

fn connections_text(connection_ids: &[&str]) -> String {
    let connections: String = connection_ids
        .iter()
        .map(|id| connection_lines(id))
        .collect();
    format!("schema = 2\n{connections}")
}

pub(super) fn config_text(connection_id: &str) -> String {
    config_text_for(&[connection_id])
}

pub(super) fn config_text_for(connection_ids: &[&str]) -> String {
    format!(
        "{}[developer_images]\n\
         runner = \"{IMAGE}\"\n\
         dind = \"sha256:{}\"\n\
         resource_probe = \"sha256:{}\"\n\
         [host]\n\
         max_jobs = 1\n\
         [host.resources]\n\
         runner_cpu_millicores = 2000\n\
         runner_memory_bytes = 4294967296\n\
         dind_cpu_millicores = 1000\n\
         dind_memory_bytes = 2147483648\n\
         operational_memory_reserve_bytes = 1073741824\n\
         [docker]\n\
         context = \"orbstack\"\n\
         platform = \"linux/arm64\"\n\
         endpoint = \"unix:///var/run/docker.sock\"\n",
        connections_text(connection_ids),
        "b".repeat(64),
        "c".repeat(64),
    )
}

pub(super) fn rust_runner_text(connection_id: &str) -> TestResult<String> {
    let draft = HostConfig::parse_draft(&format!(
        "{}[host]\nlaunch_mode = \"rust-runner\"\nmax_jobs = 1\n[docker]\nplatform = \"linux/arm64\"\n",
        connections_text(&[connection_id])
    ))?;
    let connection = draft.connections().first().ok_or("connection")?;
    let policy = build_job_authority_policy_json(
        connection,
        &inventory::json()?,
        inventory::SOURCE_SHA,
        &"d".repeat(64),
        1,
    )?;
    Ok(draft
        .with_job_authority_policy_json(&connection.connection_id, &policy)?
        .to_toml()?)
}

pub(super) fn switch_to_rust_runner(dir: &TempDir, connection_id: &str) -> TestResult<()> {
    std::fs::write(
        state_path(dir)?.join("host.toml"),
        rust_runner_text(connection_id)?,
    )?;
    Ok(())
}

pub(super) fn binding(connection_id: &str) -> TestResult<RepositoryConnection> {
    let config = HostConfig::parse(&config_text(connection_id))?;
    Ok(config.connections().first().ok_or("connection")?.clone())
}

pub(super) fn state_path(dir: &TempDir) -> TestResult<PathBuf> {
    Ok(std::fs::canonicalize(dir.path())?)
}

pub(super) async fn controller<'a>(
    dir: &TempDir,
    lock: &'a crate::daemon_lock::DaemonLock,
    host_toml: &str,
) -> TestResult<ControllerLoop<'a>> {
    let state = state_path(dir)?;
    let socket = state.join("docker.sock");
    drop(std::os::unix::net::UnixListener::bind(&socket)?);
    let host_toml = host_toml.replace(
        "unix:///var/run/docker.sock",
        &format!("unix://{}", socket.display()),
    );
    std::fs::write(state.join("host.toml"), &host_toml)?;
    let current = HostConfig::parse(&host_toml)?;
    let docker = connect_unix(current.docker.endpoint()?)?;
    let info = SystemInfo {
        id: Some(ENGINE_ID.to_owned()),
        docker_root_dir: Some("/var/lib/docker".to_owned()),
        architecture: Some("aarch64".to_owned()),
        os_type: Some("linux".to_owned()),
        ..SystemInfo::default()
    };
    let durable = EngineContext {
        engine_id: ENGINE_ID.to_owned(),
        endpoint: current.docker.endpoint()?.to_owned(),
        platform: current.docker.platform.clone(),
    };
    let selected_engine = SelectedEngineContext::capture(&durable, &info)?;
    let journal = Journal::open(&state.join("launch.db")).await?;
    let worker_images =
        VerifiedWorkerImages::for_test(&selected_engine, &"1".repeat(40), IMAGE, IMAGE)?;
    let (control_server, control_state) = ControlServer::start(
        &state,
        journal.clone(),
        &current,
        ENGINE_ID.to_owned(),
        selected_engine.docker_root_digest().to_owned(),
    )?;
    let image_authority = Arc::new(ImageAuthority::load(&current)?);
    let readiness_worker = readiness::ReadinessWorker::start(
        state.clone(),
        docker.clone(),
        journal.clone(),
        selected_engine.clone(),
        control_state.clone(),
        Arc::clone(&image_authority),
    )?;
    Ok(ControllerLoop {
        current,
        state,
        daemon_lock: lock,
        docker,
        selected_engine,
        journal,
        worker_images,
        _control_server: control_server,
        control_state,
        connection_sessions: Vec::new(),
        pending_retirements: Vec::new(),
        local_worker_health: LocalWorkerHealthSupervisor::default(),
        doctor_worker: None,
        _readiness_worker: readiness_worker,
        doctor_attempted_request_id: None,
        image_authority,
        admission_ready: false,
        rotation_due: false,
        next_profile_attempt: tokio::time::Instant::now(),
        hold_log: startup::HoldLog::default(),
        handover: None,
    })
}

pub(super) async fn session(
    controller: &ControllerLoop<'_>,
    binding: &RepositoryConnection,
) -> TestResult<PreparedConnection> {
    let guest_image = write_guest_image(&controller.state, binding, &controller.worker_images)?;
    let set = EnsuredSet {
        id: 7,
        ownership: SetOwnership::Created,
        name: binding.scale_set.name().to_owned(),
        runner_group_id: 1,
        disable_update: false,
        labels: binding.scale_set.labels().to_vec(),
    };
    Ok(PreparedConnection {
        binding: binding.clone(),
        scope: controller.journal.connection_scope(binding).await?,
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
        credentials: None,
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
