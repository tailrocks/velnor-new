// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use super::{GenerateError, one_of};

pub(super) fn fmt_release_tool_error(
    error: &GenerateError,
    f: &mut fmt::Formatter<'_>,
) -> fmt::Result {
    match error {
        GenerateError::ReleaseToolMissing { tool, runner } => write!(
            f,
            "release: mise.toml and mise.lock must pin `{tool}` on `{runner}` for the zigbuild compile of the release binaries"
        ),
        GenerateError::ReleaseToolRepeated { tool, runner } => write!(
            f,
            "release: mise.toml lists `{tool}` under more than one key on `{runner}`; keep one"
        ),
        GenerateError::ReleaseToolKeyNotAccepted { tool, runner, keys } => write!(
            f,
            "release: mise.toml pins `{tool}` under a key other than the accepted one on `{runner}`; use {}",
            one_of(keys)
        ),
        GenerateError::ReleaseToolVersionNotExact {
            tool,
            runner,
            version,
        } => write!(
            f,
            "release: mise.toml must pin `{tool}` to an exact version such as 1.2.3 on `{runner}`, not `{version}`"
        ),
        _ => unreachable!(),
    }
}
