// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    CONTROLLING_TERMINAL, NOT_FOUND, NOT_RUNNABLE, STEP_FILE_VARIABLES, TERMINAL_VARIABLE,
};
use crate::stream::separate_group;
use crate::tests_run::runs_nextest;
use std::fs::OpenOptions;
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};

fn has_terminal() -> bool {
    match std::env::var(TERMINAL_VARIABLE).as_deref() {
        Ok("1") => true,
        Ok("0") => false,
        _ => OpenOptions::new()
            .read(true)
            .open(CONTROLLING_TERMINAL)
            .is_ok(),
    }
}

pub(super) fn spawn_child(
    argv: &[String],
    receipt: Option<&super::super::crates_mirror_receipt::Slot>,
) -> Result<(std::process::Child, bool), (u8, String)> {
    let cargo = Path::new(&argv[0])
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "cargo" || name.starts_with("cargo-"));
    if cargo && argv.iter().any(|arg| arg == "--quiet" || arg == "-q") {
        return Err((
            2,
            "quiet commands cannot provide cache compilation evidence".to_owned(),
        ));
    }
    let own_group = separate_group(has_terminal());
    let mut command = Command::new(&argv[0]);
    command
        .args(&argv[1..])
        .env("CARGO_TERM_QUIET", "false")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    super::super::crates_mirror_receipt::strip(&mut command);
    if let Some(receipt) = receipt {
        receipt.authorize(&mut command);
    }
    super::super::mbx_reports::assign(&mut command, argv);
    if runs_nextest(argv) {
        for name in STEP_FILE_VARIABLES.iter().copied() {
            command.env_remove(name);
        }
    }
    if own_group {
        command.process_group(0);
    }
    let child = command.spawn().map_err(|e| {
        let code = if e.kind() == std::io::ErrorKind::NotFound {
            NOT_FOUND
        } else {
            NOT_RUNNABLE
        };
        (code, format!("cannot run {}: {e}", argv[0]))
    })?;
    Ok((child, own_group))
}
