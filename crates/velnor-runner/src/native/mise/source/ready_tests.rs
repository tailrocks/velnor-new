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

const BODY: &[u8] = b"#!/bin/sh\n";

fn digest_of(bytes: &[u8]) -> String {
    crate::expr::hex_digest(ring::digest::digest(&ring::digest::SHA256, bytes).as_ref())
}

fn inputs() -> MiseInputs {
    MiseInputs {
        version: "2026.11.10".to_owned(),
        sha256: String::new(),
        install_args: String::new(),
        binary_only: None,
        install: true,
        paths: super::super::inputs::PathSwitches {
            env: true,
            export_path: true,
            add_shims_to_path: true,
        },
    }
}

fn ready_store(scratch: &Scratch) -> PathBuf {
    let tools = scratch.0.join("tools");
    make(&tools.join(key().as_str()));
    std::fs::write(tools.join(key().as_str()).join(".ready"), "")
        .unwrap_or_else(|error| panic!("write .ready: {error}"));
    tools
}

fn host_binary_path(tools: &Path) -> PathBuf {
    tools.join("mise/2026.11.10/mise")
}

async fn chosen(tools: &Path, expected: &str) -> Result<Option<PathBuf>, ExecError> {
    host_binary(open(tools).as_ref(), &key(), &inputs(), expected).await
}

#[tokio::test]
async fn a_ready_marker_without_the_host_binary_falls_back_to_the_job_source() {
    let scratch = Scratch::new("ready-no-binary");
    let tools = ready_store(&scratch);

    let chosen = chosen(&tools, &digest_of(BODY)).await;

    assert!(matches!(chosen, Ok(None)), "{chosen:?}");
}

#[tokio::test]
async fn a_ready_marker_with_an_unsafe_host_binary_is_an_error() {
    let scratch = Scratch::new("ready-bad-binary");
    let tools = ready_store(&scratch);
    make(&host_binary_path(&tools));

    let chosen = chosen(&tools, &digest_of(BODY)).await;

    assert!(matches!(chosen, Err(ExecError::Invalid(_))), "{chosen:?}");
}

#[tokio::test]
async fn a_ready_marker_with_the_pinned_host_binary_selects_the_host_store() {
    let scratch = Scratch::new("ready-binary");
    let tools = ready_store(&scratch);
    make(&tools.join("mise/2026.11.10"));
    std::fs::write(host_binary_path(&tools), BODY)
        .unwrap_or_else(|error| panic!("write mise: {error}"));

    let chosen = chosen(&tools, &digest_of(BODY)).await;

    assert!(matches!(chosen, Ok(Some(_))), "{chosen:?}");
}

#[tokio::test]
async fn a_host_binary_that_is_not_the_pinned_one_is_refused_without_a_job_digest() {
    let scratch = Scratch::new("ready-planted");
    let tools = ready_store(&scratch);
    make(&tools.join("mise/2026.11.10"));
    std::fs::write(host_binary_path(&tools), b"planted")
        .unwrap_or_else(|error| panic!("write mise: {error}"));

    let chosen = chosen(&tools, &digest_of(BODY)).await;

    assert!(
        matches!(&chosen, Err(ExecError::Invalid(message)) if message.contains("sha256 mismatch")),
        "{chosen:?}"
    );
}

#[test]
fn a_host_binary_fifo_is_refused_without_blocking() {
    let scratch = Scratch::new("binary-fifo");
    let tools = ready_store(&scratch);
    make(&tools.join("mise/2026.11.10"));
    let fifo = host_binary_path(&tools);
    let made = std::process::Command::new("mkfifo")
        .arg(&fifo)
        .status()
        .unwrap_or_else(|error| panic!("run mkfifo: {error}"));
    assert!(made.success());
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap_or_else(|error| panic!("runtime: {error}"));
        let _ = sender.send(runtime.block_on(chosen(&tools, &digest_of(BODY))));
    });

    let decided = receiver.recv_timeout(Duration::from_secs(5));

    if decided.is_err() {
        let _writer = std::fs::OpenOptions::new().write(true).open(&fifo);
        panic!("locate_binary blocked on a FIFO host binary");
    }
    assert!(
        matches!(&decided, Ok(Err(ExecError::Invalid(message))) if message.contains("not a regular file")),
        "{decided:?}"
    );
}
