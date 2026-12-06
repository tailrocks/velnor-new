// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use crate::error::ReleaseError;

impl ReleaseError {
    pub(crate) fn fmt_binary(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownPlatform { package, platform } => write!(
                f,
                ".velnor/release.toml: binary {package} names unknown platform {platform:?}"
            ),
            Self::InvalidBinName { package, bin } => write!(
                f,
                ".velnor/release.toml: binary {package} names bin {bin:?}, which is not a valid binary name"
            ),
            Self::EmptyPlatforms { package } => write!(
                f,
                ".velnor/release.toml: binary {package} must name at least one platform"
            ),
            Self::DuplicateBinary { package } => write!(
                f,
                ".velnor/release.toml: package {package} has more than one [[binaries]] entry"
            ),
            Self::KeyNeedsFormat {
                package,
                key,
                format,
            } => write!(
                f,
                ".velnor/release.toml: binary {package} sets {key}, which needs format = \"{format}\""
            ),
            Self::MuslNeedsLinux { package } => write!(
                f,
                ".velnor/release.toml: binary {package} sets target = \"musl\", which needs a linux platform"
            ),
            Self::InvalidDeploymentTarget { package, value } => write!(
                f,
                ".velnor/release.toml: binary {package} has macos_deployment_target {value:?}, which must look like \"11.0\""
            ),
            Self::DeploymentTargetBelowMinimum {
                package,
                value,
                minimum,
            } => write!(
                f,
                ".velnor/release.toml: binary {package} has macos_deployment_target {value:?}, which must be at least {minimum} for its selected macOS platforms"
            ),
            Self::DeploymentTargetNeedsMacos { package } => write!(
                f,
                ".velnor/release.toml: binary {package} sets macos_deployment_target, which needs a macos platform"
            ),
            Self::MacosRunnerNeedsMacos { package } => write!(
                f,
                ".velnor/release.toml: binary {package} sets macos_runner, which needs a macos platform"
            ),
            Self::InvalidBuildSetup { package, value } => write!(
                f,
                ".velnor/release.toml: binary {package} has build_setup {value:?}, which must be a relative path of letters, digits, \".\", \"_\", \"-\" and \"/\" without \"..\""
            ),
            Self::BuildSetupNotTracked { package, value } => write!(
                f,
                ".velnor/release.toml: binary {package} has build_setup {value:?}, which is not a tracked regular file"
            ),
            Self::BuildSetupNeedsGnu { package } => write!(
                f,
                ".velnor/release.toml: binary {package} sets build_setup, which needs target = \"gnu\" (zig ignores the system libraries of the runner)"
            ),
            Self::BuildSetupNeedsLinux { package } => write!(
                f,
                ".velnor/release.toml: binary {package} sets build_setup, which needs a linux platform"
            ),
            Self::InvalidBundle {
                package,
                entry,
                reason,
            } => write!(
                f,
                ".velnor/release.toml: binary {package} bundle entry {entry:?} {reason}"
            ),
            Self::InvalidAssetName { package, template } => write!(
                f,
                ".velnor/release.toml: binary {package} has asset_name {template:?}, which must use only letters, digits, '.', '_', '-' and the placeholders {{{{ bin }}}}, {{{{ platform }}}}, {{{{ target }}}} and {{{{ version }}}}, must name {{{{ platform }}}} or {{{{ target }}}}, may use {{{{ version }}}} only when the tag name ends in the version, and must expand, with a version of up to 32 bytes and the longest sidecar suffix, to a file name of at most 255 bytes"
            ),
            _ => Ok(()),
        }
    }
}
