// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use bollard::Docker;
use bollard::errors::Error as DockerError;

use crate::docker_client::docker_deadline;
use crate::scale_set::EnsureError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ContainerObservation {
    Live,
    Stopped,
    Absent,
}

pub(crate) async fn observe_container(
    docker: &Docker,
    id: &str,
) -> Result<ContainerObservation, EnsureError> {
    let response = docker_deadline(docker.inspect_container(id, None))
        .await
        .map_err(|_| inspect_error(0))?;
    classify_inspect(response)
}

pub(crate) fn classify_inspect(
    response: Result<bollard::models::ContainerInspectResponse, DockerError>,
) -> Result<ContainerObservation, EnsureError> {
    match response {
        Ok(info) => match info.state {
            Some(state) => still_live(&state),
            None => Err(inspect_error(200)),
        },
        Err(DockerError::DockerResponseServerError {
            status_code: 404, ..
        }) => Ok(ContainerObservation::Absent),
        Err(DockerError::DockerResponseServerError { status_code, .. }) => {
            Err(inspect_error(status_code))
        }
        Err(_) => Err(inspect_error(0)),
    }
}

fn still_live(
    state: &bollard::models::ContainerState,
) -> Result<ContainerObservation, EnsureError> {
    use bollard::models::ContainerStateStatusEnum as Status;
    match state.status {
        Some(
            Status::CREATED
            | Status::RUNNING
            | Status::PAUSED
            | Status::RESTARTING
            | Status::REMOVING
            | Status::STOPPING,
        ) => Ok(ContainerObservation::Live),
        Some(Status::EXITED | Status::DEAD | Status::STOPPED) => Ok(ContainerObservation::Stopped),
        Some(Status::EMPTY) | None => Err(inspect_error(200)),
    }
}

const fn inspect_error(status: u16) -> EnsureError {
    EnsureError::Unexpected {
        status,
        step: "docker inspect",
    }
}

#[cfg(test)]
mod tests {
    use bollard::models::{ContainerInspectResponse, ContainerState, ContainerStateStatusEnum};

    use super::{ContainerObservation, classify_inspect};

    #[test]
    fn stopped_is_terminal_while_nonterminal_and_empty_states_keep_their_classification() {
        for (status, expected) in [
            (
                ContainerStateStatusEnum::STOPPED,
                Some(ContainerObservation::Stopped),
            ),
            (
                ContainerStateStatusEnum::EXITED,
                Some(ContainerObservation::Stopped),
            ),
            (
                ContainerStateStatusEnum::RUNNING,
                Some(ContainerObservation::Live),
            ),
            (ContainerStateStatusEnum::EMPTY, None),
        ] {
            let response = ContainerInspectResponse {
                state: Some(ContainerState {
                    status: Some(status),
                    ..Default::default()
                }),
                ..Default::default()
            };
            assert_eq!(classify_inspect(Ok(response)).ok(), expected);
        }
    }
}
