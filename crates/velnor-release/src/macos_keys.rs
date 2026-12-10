// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ReleaseTarget;
use crate::error::ReleaseError;
use crate::macos_version::{MacosDeploymentTargetError, validate_macos_deployment_target};
use crate::target::DEFAULT_MACOS_DEPLOYMENT_TARGET;
use crate::velnor_config::refuse_expressions;

pub(crate) fn macos_deployment_target(
    package: &str,
    value: Option<String>,
    platforms: &[ReleaseTarget],
) -> Result<String, ReleaseError> {
    let Some(value) = value else {
        return Ok(DEFAULT_MACOS_DEPLOYMENT_TARGET.to_owned());
    };
    refuse_expressions("binaries.macos_deployment_target", &[&value])?;
    if platforms.iter().all(|platform| !platform.is_macos()) {
        return Err(ReleaseError::DeploymentTargetNeedsMacos {
            package: package.to_owned(),
        });
    }
    match validate_macos_deployment_target(&value, platforms.iter().copied()) {
        Ok(_) => Ok(value),
        Err(MacosDeploymentTargetError::Invalid) => Err(ReleaseError::InvalidDeploymentTarget {
            package: package.to_owned(),
            value,
        }),
        Err(MacosDeploymentTargetError::BelowMinimum { minimum }) => {
            Err(ReleaseError::DeploymentTargetBelowMinimum {
                package: package.to_owned(),
                value,
                minimum,
            })
        }
    }
}
