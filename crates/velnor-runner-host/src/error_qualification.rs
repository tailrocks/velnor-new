// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::HostError;

impl From<velnor_runner_qualification::QualificationError> for HostError {
    fn from(error: velnor_runner_qualification::QualificationError) -> Self {
        use velnor_runner_qualification::QualificationError;
        match error {
            QualificationError::Docker => Self::Docker,
            QualificationError::DockerTimeout => Self::DockerTimeout,
            QualificationError::Identity => Self::Identity,
            QualificationError::Ownership => Self::Ownership,
            QualificationError::Cleanup => Self::Cleanup,
            QualificationError::ContainerCreateUncertain => Self::ContainerCreateUncertain,
            QualificationError::VolumeCreateUncertain => Self::VolumeCreateUncertain,
            QualificationError::DindReadiness => Self::DindReadiness,
            QualificationError::Frame => Self::Frame,
        }
    }
}
