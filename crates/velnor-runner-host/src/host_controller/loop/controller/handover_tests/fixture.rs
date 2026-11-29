// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{path::PathBuf, sync::Arc};

use bollard::models::SystemInfo;
use tempfile::TempDir;

use super::super::{ControllerLoop, readiness, startup};
use crate::{
    config::{HostConfig, RepositoryConnection},
    controller_ipc::ControlServer,
    docker_client::connect_unix,
    host_controller::loop_driver::{
        supervision::LocalWorkerHealthSupervisor,
        transitions::{JournalEffects, begin_handover},
    },
    journal::{EngineContext, Journal},
    launch::{ImageAuthority, SelectedEngineContext, VerifiedWorkerImages},
};

pub(super) type TestResult<T> = Result<T, Box<dyn std::error::Error>>;

const ENGINE_ID: &str = "engine-handover-test";
const IMAGE: &str = "sha256:aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

pub(super) fn config_text(connection_id: &str) -> String {
    format!(
        "schema = 2\n\
         [[connections]]\n\
         connection_id = \"{connection_id}\"\n\
         repository_id = 42\n\
         repository = \"tailrocks/velnor-lab\"\n\
         credential_ref = \"keychain:com.tailrocks.velnor.host/{connection_id}\"\n\
         [connections.scale_set]\n\
         name = \"ubuntu-26.04-arm-scale-set\"\n\
         labels = [\"velnor\", \"ubuntu-26.04-arm-scale-set\"]\n\
         [connections.source_policy]\n\
         mode = \"branch_restricted\"\n\
         branches = [\"main\"]\n\
         tag_prefixes = []\n\
         events = [\"push\"]\n\
         pull_request_rules = []\n\
         [developer_images]\n\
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
        "b".repeat(64),
        "c".repeat(64),
    )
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
    std::fs::write(state.join("host.toml"), host_toml)?;
    let current = HostConfig::parse(host_toml)?;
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

pub(super) async fn begin(controller: &mut ControllerLoop<'_>) {
    let mut effects = JournalEffects {
        state: &controller.state,
        journal: &controller.journal,
        control_state: &controller.control_state,
        selected_engine: &controller.selected_engine,
        worker_images: &controller.worker_images,
        image_authority: &controller.image_authority,
        docker: &controller.docker,
        connection_sessions: &mut controller.connection_sessions,
    };
    controller.handover = begin_handover(
        &mut controller.current,
        &mut controller.pending_retirements,
        &mut effects,
    )
    .await;
}
