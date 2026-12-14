// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use super::config::RawTest;
use super::{ContentProblem, FormulaTest, HomebrewError, PlatformProblem};
use crate::{
    DEFAULT_MACOS_DEPLOYMENT_TARGET, MacosDeploymentTargetError, ReleaseTarget,
    validate_macos_deployment_target,
};

pub(super) fn formula_test(formula: &str, test: RawTest) -> Result<FormulaTest, HomebrewError> {
    if let Some(argument) = test
        .args
        .iter()
        .find(|argument| !valid_test_argument(argument))
    {
        return Err(HomebrewError::content(
            formula,
            ContentProblem::InvalidTestArgument {
                value: argument.clone(),
            },
        ));
    }
    if test.expect.is_empty() || test.expect.chars().any(char::is_control) {
        return Err(HomebrewError::content(
            formula,
            ContentProblem::InvalidTestExpectation,
        ));
    }
    Ok(FormulaTest {
        args: test.args,
        expect: test.expect,
    })
}

fn valid_test_argument(argument: &str) -> bool {
    !argument.is_empty()
        && argument.bytes().all(|byte| {
            byte.is_ascii_alphanumeric()
                || matches!(
                    byte,
                    b'.' | b'_' | b'=' | b':' | b'/' | b'@' | b'%' | b'+' | b'-'
                )
        })
}

pub(super) fn deployment_target(
    formula: &str,
    value: Option<String>,
    assets: &BTreeMap<ReleaseTarget, String>,
) -> Result<String, HomebrewError> {
    let Some(value) = value else {
        return Ok(DEFAULT_MACOS_DEPLOYMENT_TARGET.to_owned());
    };
    match validate_macos_deployment_target(&value, assets.keys().copied()) {
        Err(MacosDeploymentTargetError::Invalid) => Err(HomebrewError::platform(
            formula,
            PlatformProblem::InvalidDeploymentTarget { value },
        )),
        Err(MacosDeploymentTargetError::BelowMinimum { minimum }) => Err(HomebrewError::platform(
            formula,
            PlatformProblem::DeploymentTargetBelowMinimum { value, minimum },
        )),
        Ok(_) if assets.keys().any(|target| target.is_macos()) => Ok(value),
        Ok(_) => Err(HomebrewError::platform(
            formula,
            PlatformProblem::DeploymentTargetNeedsMacos,
        )),
    }
}
