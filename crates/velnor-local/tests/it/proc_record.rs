// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#![cfg(target_os = "linux")]

#[path = "../../src/io/supervisor/record.rs"]
mod record;

use std::io::Read;
use std::process::Command;

#[test]
fn a_process_reaped_between_the_open_and_the_read_is_gone() {
    let mut child = Command::new("/usr/bin/sleep")
        .arg("60")
        .spawn()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let mut file = std::fs::File::open(format!("/proc/{}/cmdline", child.id()))
        .unwrap_or_else(|e| unreachable!("{e}"));
    child.kill().unwrap_or_else(|e| unreachable!("{e}"));
    child.wait().unwrap_or_else(|e| unreachable!("{e}"));
    let mut bytes = Vec::new();
    let read = file.read_to_end(&mut bytes).map(|_| bytes);
    let line = record::command_line(read);
    assert!(matches!(line, Ok(None)), "{line:?}");
}
