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

fn inputs() -> MiseInputs {
    MiseInputs {
        version: "2026.11.10".to_owned(),
        sha256: String::new(),
        install_args: String::new(),
        binary_only: None,
    }
}

fn ready_store(scratch: &Scratch) -> PathBuf {
    let tools = scratch.0.join("tools");
    make(&tools.join(key().as_str()));
    std::fs::write(tools.join(key().as_str()).join(".ready"), "")
        .unwrap_or_else(|error| panic!("write .ready: {error}"));
    tools
}

#[tokio::test]
async fn a_ready_marker_without_the_host_binary_falls_back_to_the_job_source() {
    let scratch = Scratch::new("ready-no-binary");
    let tools = ready_store(&scratch);

    let chosen = host_binary(open(&tools).as_ref(), &key(), &inputs()).await;

    assert!(matches!(chosen, Ok(None)), "{chosen:?}");
}

#[tokio::test]
async fn a_ready_marker_with_an_unsafe_host_binary_is_an_error() {
    let scratch = Scratch::new("ready-bad-binary");
    let tools = ready_store(&scratch);
    make(&tools.join("mise/2026.11.10/mise"));

    let chosen = host_binary(open(&tools).as_ref(), &key(), &inputs()).await;

    assert!(matches!(chosen, Err(ExecError::Invalid(_))), "{chosen:?}");
}

#[tokio::test]
async fn a_ready_marker_with_the_host_binary_selects_the_host_store() {
    let scratch = Scratch::new("ready-binary");
    let tools = ready_store(&scratch);
    make(&tools.join("mise/2026.11.10"));
    std::fs::write(tools.join("mise/2026.11.10/mise"), "")
        .unwrap_or_else(|error| panic!("write mise: {error}"));

    let chosen = host_binary(open(&tools).as_ref(), &key(), &inputs()).await;

    assert!(matches!(chosen, Ok(Some(_))), "{chosen:?}");
}
