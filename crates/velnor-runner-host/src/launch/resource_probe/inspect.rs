// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use bollard::{
    Docker,
    errors::Error as DockerError,
    models::{ContainerInspectResponse, ContainerStateStatusEnum, HostConfigCgroupnsModeEnum},
};

use crate::error::HostError;

use super::lifecycle::Deadline;
use super::projection::ProbeProjection;

pub(super) async fn by_reference(
    docker: &Docker,
    reference: &str,
    deadline: &Deadline,
) -> Result<Option<ContainerInspectResponse>, HostError> {
    match deadline
        .docker(docker.inspect_container(reference, None))
        .await?
    {
        Ok(response) => Ok(Some(response)),
        Err(DockerError::DockerResponseServerError {
            status_code: 404, ..
        }) => Ok(None),
        Err(_) => Err(HostError::Docker),
    }
}

pub(super) fn matches(
    projection: &ProbeProjection,
    response: &ContainerInspectResponse,
    container_id: &str,
) -> bool {
    let name = format!("/{}", projection.name);
    response.id.as_deref() == Some(container_id)
        && response.name.as_deref() == Some(name.as_str())
        && response.image.as_deref() == Some(projection.image.runtime_id())
        && response.restart_count == Some(0)
        && response.path.as_deref() == Some("/velnor/resource-probe")
        && response
            .args
            .as_deref()
            .is_none_or(|args| args == expected_arguments(projection.purpose))
        && config_matches(projection, response, container_id)
        && host_matches(projection, response)
        && mounts_match(projection, response)
}

fn expected_arguments(purpose: crate::journal::ResourceProbePurpose) -> Vec<String> {
    match purpose {
        crate::journal::ResourceProbePurpose::Capacity => Vec::new(),
        crate::journal::ResourceProbePurpose::OwnedCgroups => {
            vec!["--mode".to_owned(), "owned_container_cgroup".to_owned()]
        }
        crate::journal::ResourceProbePurpose::CleanupObserver => {
            vec!["--mode".to_owned(), "cleanup_observer".to_owned()]
        }
    }
}

pub(in crate::launch) fn exited_successfully(response: &ContainerInspectResponse) -> bool {
    response.state.as_ref().is_some_and(|state| {
        matches!(
            state.status,
            Some(ContainerStateStatusEnum::EXITED | ContainerStateStatusEnum::STOPPED)
        ) && state.running == Some(false)
            && state.exit_code == Some(0)
            && state.oom_killed == Some(false)
    })
}

pub(super) fn running(response: &ContainerInspectResponse) -> bool {
    response.state.as_ref().is_some_and(|state| {
        matches!(
            state.status,
            Some(
                ContainerStateStatusEnum::RUNNING
                    | ContainerStateStatusEnum::PAUSED
                    | ContainerStateStatusEnum::RESTARTING
                    | ContainerStateStatusEnum::STOPPING
            )
        )
    })
}

pub(super) fn running_host_pid(response: &ContainerInspectResponse) -> Option<u32> {
    let state = response.state.as_ref()?;
    if state.status != Some(ContainerStateStatusEnum::RUNNING) || state.running != Some(true) {
        return None;
    }
    u32::try_from(state.pid?).ok().filter(|pid| *pid > 0)
}

pub(super) fn created(response: &ContainerInspectResponse) -> bool {
    response.state.as_ref().is_some_and(|state| {
        state.status == Some(ContainerStateStatusEnum::CREATED) && state.running == Some(false)
    })
}

pub(super) fn exited(response: &ContainerInspectResponse) -> bool {
    response.state.as_ref().is_some_and(|state| {
        matches!(
            state.status,
            Some(
                ContainerStateStatusEnum::EXITED
                    | ContainerStateStatusEnum::DEAD
                    | ContainerStateStatusEnum::STOPPED
            )
        ) && state.running == Some(false)
    })
}

pub(super) fn created_or_exited(response: &ContainerInspectResponse) -> bool {
    created(response) || exited(response)
}

fn config_matches(
    projection: &ProbeProjection,
    response: &ContainerInspectResponse,
    container_id: &str,
) -> bool {
    let Some(mut actual) = response.config.clone() else {
        return false;
    };
    let Some(expected) = super::projection::expected_container_config(projection) else {
        return false;
    };
    normalize_docker_defaults(&mut actual, container_id) && actual == expected
}

fn normalize_docker_defaults(actual: &mut bollard::models::ContainerConfig, id: &str) -> bool {
    let Some(short_id) = id.get(..12) else {
        return false;
    };
    if actual
        .hostname
        .as_deref()
        .is_some_and(|hostname| !hostname.is_empty() && hostname != short_id)
        || actual
            .domainname
            .as_deref()
            .is_some_and(|domain| !domain.is_empty())
    {
        return false;
    }
    actual.hostname = None;
    actual.domainname = None;
    if actual.cmd.as_ref().is_some_and(Vec::is_empty) {
        actual.cmd = None;
    }
    if actual.network_disabled == Some(false) {
        return false;
    }
    if actual.network_disabled.is_none() {
        actual.network_disabled = Some(true);
    }
    if actual.exposed_ports.as_ref().is_some_and(Vec::is_empty) {
        actual.exposed_ports = None;
    }
    if actual.volumes.as_ref().is_some_and(Vec::is_empty) {
        actual.volumes = None;
    }
    if actual.on_build.as_ref().is_some_and(Vec::is_empty) {
        actual.on_build = None;
    }
    if actual.args_escaped == Some(false) {
        actual.args_escaped = None;
    }
    true
}

fn host_matches(projection: &ProbeProjection, response: &ContainerInspectResponse) -> bool {
    let Some(actual) = response.host_config.as_ref() else {
        return false;
    };
    let (cpu_period, cpu_quota, memory, memory_swap, pids_limit) =
        super::projection::resource_limits();
    actual.auto_remove == Some(false)
        && actual.privileged == Some(false)
        && actual.readonly_rootfs == Some(true)
        && actual.cpu_period == Some(cpu_period)
        && actual.cpu_quota == Some(cpu_quota)
        && actual.memory == Some(memory)
        && actual.memory_swap == Some(memory_swap)
        && actual.pids_limit == Some(pids_limit)
        && no_resource_limit(actual.cpu_shares)
        && no_resource_limit(actual.cpu_realtime_period)
        && no_resource_limit(actual.cpu_realtime_runtime)
        && actual.cpuset_cpus.as_deref().is_none_or(str::is_empty)
        && actual.cpuset_mems.as_deref().is_none_or(str::is_empty)
        && no_resource_limit(actual.memory_reservation)
        && no_resource_limit(actual.memory_swappiness)
        && no_resource_limit(actual.nano_cpus)
        && actual.oom_kill_disable.is_none_or(|disabled| !disabled)
        && no_resource_limit(actual.cpu_count)
        && no_resource_limit(actual.cpu_percent)
        && actual.network_mode.as_deref() == Some("none")
        && actual.cgroupns_mode == Some(HostConfigCgroupnsModeEnum::HOST)
        && actual.pid_mode.as_deref() == Some("host")
        && actual.cap_drop.as_deref() == Some(["ALL".to_owned()].as_slice())
        && cap_add_matches(projection.purpose, actual.cap_add.as_deref())
        && security_opt_matches(actual.security_opt.as_deref())
        && actual.devices.as_ref().is_none_or(Vec::is_empty)
        && actual.device_requests.as_ref().is_none_or(Vec::is_empty)
        && actual.binds.as_ref().is_none_or(Vec::is_empty)
        && actual.volumes_from.as_ref().is_none_or(Vec::is_empty)
        && actual
            .port_bindings
            .as_ref()
            .is_none_or(std::collections::HashMap::is_empty)
        && actual.restart_policy.as_ref().is_none_or(|policy| {
            policy.name.is_none_or(|name| {
                matches!(
                    name,
                    bollard::models::RestartPolicyNameEnum::EMPTY
                        | bollard::models::RestartPolicyNameEnum::NO
                )
            }) && policy.maximum_retry_count.is_none_or(|count| count == 0)
        })
        && actual.mounts.as_ref().is_some_and(|mounts| {
            mounts.len() == 2
                && mounts.iter().any(|mount| {
                    expected_bind(mount, projection.root.path(), "/velnor/docker-root")
                })
                && mounts.iter().any(|mount| {
                    expected_bind(
                        mount,
                        super::projection::CGROUP_TARGET,
                        super::projection::CGROUP_TARGET,
                    )
                })
        })
}

fn expected_bind(mount: &bollard::models::Mount, source: &str, target: &str) -> bool {
    mount.source.as_deref() == Some(source)
        && mount.target.as_deref() == Some(target)
        && mount
            .typ
            .as_ref()
            .is_some_and(|kind| kind.to_string() == "bind")
        && mount.read_only == Some(true)
}

fn no_resource_limit(value: Option<i64>) -> bool {
    value.is_none_or(|value| value == 0)
}

fn cap_add_matches(
    purpose: crate::journal::ResourceProbePurpose,
    cap_add: Option<&[String]>,
) -> bool {
    match purpose {
        crate::journal::ResourceProbePurpose::Capacity => cap_add.is_none_or(<[String]>::is_empty),
        crate::journal::ResourceProbePurpose::OwnedCgroups
        | crate::journal::ResourceProbePurpose::CleanupObserver => match cap_add {
            Some([first, second]) => {
                let first = first.strip_prefix("CAP_").unwrap_or(first);
                let second = second.strip_prefix("CAP_").unwrap_or(second);
                (first == "DAC_READ_SEARCH" && second == "SYS_PTRACE")
                    || (first == "SYS_PTRACE" && second == "DAC_READ_SEARCH")
            }
            _ => false,
        },
    }
}

fn security_opt_matches(security_opt: Option<&[String]>) -> bool {
    match security_opt {
        Some([only]) => only == "no-new-privileges:true",
        Some([first, second]) => {
            (first == "no-new-privileges:true" && second == "label=disable")
                || (first == "label=disable" && second == "no-new-privileges:true")
        }
        _ => false,
    }
}

fn mounts_match(projection: &ProbeProjection, response: &ContainerInspectResponse) -> bool {
    response.mounts.as_ref().is_some_and(|mounts| {
        mounts.len() == 2
            && mounts
                .iter()
                .any(|mount| expected_mount(mount, projection.root.path(), "/velnor/docker-root"))
            && mounts.iter().any(|mount| {
                expected_mount(
                    mount,
                    super::projection::CGROUP_TARGET,
                    super::projection::CGROUP_TARGET,
                )
            })
    })
}

fn expected_mount(mount: &bollard::models::MountPoint, source: &str, target: &str) -> bool {
    mount.source.as_deref() == Some(source)
        && mount.destination.as_deref() == Some(target)
        && mount.typ.as_deref() == Some("bind")
        && mount.rw == Some(false)
}
