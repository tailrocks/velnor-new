// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub(crate) const BUILD_COMMIT: &str = match option_env!("VELNOR_COMMIT") {
    Some(commit) => commit,
    None => "unknown",
};

pub(crate) fn version_text() -> String {
    format!("{} ({})", env!("CARGO_PKG_VERSION"), BUILD_COMMIT)
}
