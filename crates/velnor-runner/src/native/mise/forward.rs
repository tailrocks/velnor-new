// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::isolation::StoreEnv;
use crate::native::mise_policy::ENV_ALLOWLIST;

const RUSTUP_HOME: &str = "RUSTUP_HOME";
const RUSTUP_TOOLCHAIN: &str = "RUSTUP_TOOLCHAIN";

const LATER_STEP_MISE: [(&str, &str); 4] = [
    (
        "MISE_DATA_DIR",
        "a mise shim on the later PATH finds the installs only here; without it the shim installs into the default data directory",
    ),
    (
        "MISE_AUTO_INSTALL",
        "a shim run where a committed [tools] entry names an uninstalled version fetches it unless this is false",
    ),
    (
        "MISE_CARGO_HOME",
        "the rust shims resolve the store cargo home through this name",
    ),
    (
        "MISE_RUSTUP_HOME",
        "the rust shims resolve the store rustup home through this name",
    ),
];

pub(super) fn is_later_step_mise(name: &str) -> bool {
    LATER_STEP_MISE.iter().any(|(kept, _)| *kept == name)
}

fn is_bare_toolchain(value: &str) -> bool {
    value.starts_with(|first: char| first.is_ascii_alphanumeric())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

pub(super) fn is_forwarded(name: &str, value: &str, store: &StoreEnv) -> bool {
    match name {
        RUSTUP_HOME => Path::new(value) == store.rustup_home,
        RUSTUP_TOOLCHAIN => is_bare_toolchain(value),
        _ => ENV_ALLOWLIST.contains(&name),
    }
}
