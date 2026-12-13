// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::OsString;
use std::process::Command;

const STARTED_BY_CARGO_RUN: &str = "CARGO_PKG_NAME";
const TOOLCHAIN_CARGO: &str = "CARGO";

fn started_by_cargo_run() -> bool {
    std::env::var_os(STARTED_BY_CARGO_RUN).is_some()
}

pub(crate) fn leave_cargo_run(command: &mut Command) {
    if started_by_cargo_run() {
        command.env_remove(TOOLCHAIN_CARGO);
    }
}

pub(crate) fn inherited_cargo() -> Option<OsString> {
    if started_by_cargo_run() {
        None
    } else {
        std::env::var_os(TOOLCHAIN_CARGO)
    }
}
