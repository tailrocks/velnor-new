// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use super::isolation::StoreEnv;
use crate::native::mise_policy::ENV_ALLOWLIST;

const RUSTUP_HOME: &str = "RUSTUP_HOME";
const RUSTUP_TOOLCHAIN: &str = "RUSTUP_TOOLCHAIN";

const LATER_STEP_MISE: [&str; 4] = [
    "MISE_DATA_DIR",
    "MISE_AUTO_INSTALL",
    "MISE_CARGO_HOME",
    "MISE_RUSTUP_HOME",
];

pub(super) fn is_later_step_mise(name: &str) -> bool {
    LATER_STEP_MISE.contains(&name)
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
