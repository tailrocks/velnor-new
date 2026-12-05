// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::ReleaseTarget;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct MacosVersion {
    pub major: u16,
    pub minor: u8,
}

impl MacosVersion {
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (major, minor) = text.split_once('.')?;
        let major = digits(major)?;
        let minor = digits(minor)?;
        (major >= 10).then_some(Self {
            major: u16::try_from(major).ok()?,
            minor: u8::try_from(minor).ok()?,
        })
    }
}

fn digits(part: &str) -> Option<u32> {
    let valid = (1..=2).contains(&part.len()) && part.bytes().all(|byte| byte.is_ascii_digit());
    valid.then(|| part.parse().ok()).flatten()
}

impl fmt::Display for MacosVersion {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}", self.major, self.minor)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MacosDeploymentTargetError {
    Invalid,
    BelowMinimum { minimum: MacosVersion },
}

pub fn validate_macos_deployment_target(
    value: &str,
    targets: impl IntoIterator<Item = ReleaseTarget>,
) -> Result<MacosVersion, MacosDeploymentTargetError> {
    let version = MacosVersion::parse(value).ok_or(MacosDeploymentTargetError::Invalid)?;
    match targets
        .into_iter()
        .filter_map(ReleaseTarget::macos_minimum)
        .max()
    {
        Some(minimum) if version < minimum => {
            Err(MacosDeploymentTargetError::BelowMinimum { minimum })
        }
        _ => Ok(version),
    }
}
