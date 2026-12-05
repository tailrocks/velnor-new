// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::mpsc;
use std::time::Duration;

use super::super::testing::Scratch;
use super::tests::{key, make, open};
use super::*;

#[test]
fn a_ready_fifo_selects_the_job_home_without_blocking() {
    let scratch = Scratch::new("ready-fifo");
    let tools = scratch.0.join("tools");
    let directory = tools.join(key().as_str());
    make(&directory);
    let fifo = directory.join(".ready");
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap_or_else(|error| panic!("run mkfifo: {error}"));
    assert!(made.success());
    let opened = open(&tools);
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(host_ready(opened.as_ref(), &key()));
    });

    let decided = receiver.recv_timeout(Duration::from_secs(5));

    if decided.is_err() {
        let _writer = std::fs::OpenOptions::new().write(true).open(&fifo);
        panic!("host_ready blocked on a .ready FIFO");
    }
    assert!(matches!(decided, Ok(Ok(false))), "{decided:?}");
}
