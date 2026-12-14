// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::{Command, Stdio};

use super::{LABEL, LAUNCHCTL};

pub(super) fn enable_argv(uid: u32) -> Vec<String> {
    vec![
        LAUNCHCTL.to_owned(),
        "enable".to_owned(),
        format!("gui/{uid}/{LABEL}"),
    ]
}

pub(super) fn launchd_loaded(uid: u32) -> bool {
    let target = format!("gui/{uid}/{LABEL}");
    Command::new(LAUNCHCTL)
        .arg("print")
        .arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}
