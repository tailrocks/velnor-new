// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::ReleaseTarget;
use crate::error::ReleaseError;
use crate::error_family::FamilyError;

pub(super) fn platforms(
    package: &str,
    names: Option<Vec<String>>,
) -> Result<Vec<ReleaseTarget>, ReleaseError> {
    match names {
        None => Ok(ReleaseTarget::DEFAULT.to_vec()),
        Some(names) if names.is_empty() => Err(ReleaseError::EmptyPlatforms {
            package: package.to_owned(),
        }),
        Some(names) => {
            let mut platforms = Vec::new();
            for name in names {
                let platform =
                    ReleaseTarget::parse(&name).ok_or_else(|| ReleaseError::UnknownPlatform {
                        package: package.to_owned(),
                        platform: name,
                    })?;
                if !platforms.contains(&platform) {
                    platforms.push(platform);
                }
            }
            Ok(platforms)
        }
    }
}

pub(super) fn optional_platforms(
    package: &str,
    names: Vec<String>,
    platforms: &[ReleaseTarget],
) -> Result<Vec<ReleaseTarget>, ReleaseError> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let optional = self::platforms(package, Some(names))?;
    if let Some(platform) = optional
        .iter()
        .find(|platform| !platforms.contains(platform))
    {
        return Err(FamilyError::OptionalPlatformNotBuilt {
            package: package.to_owned(),
            platform: platform.file_suffix(),
        }
        .into());
    }
    if platforms.iter().all(|platform| optional.contains(platform)) {
        return Err(FamilyError::EveryPlatformOptional {
            package: package.to_owned(),
        }
        .into());
    }
    Ok(optional)
}
