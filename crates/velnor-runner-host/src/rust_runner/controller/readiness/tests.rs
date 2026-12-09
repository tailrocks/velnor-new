// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::sync::mpsc;
use std::time::Duration;

use super::{FILE, assess};
use crate::readiness::Readiness;

#[test]
fn a_fifo_in_place_of_the_heartbeat_is_degraded_and_does_not_block()
-> Result<(), Box<dyn std::error::Error>> {
    let state = tempfile::tempdir()?;
    assert!(
        std::process::Command::new("mkfifo")
            .arg(state.path().join(FILE))
            .status()?
            .success()
    );
    let (sender, receiver) = mpsc::channel();
    let path = state.path().to_path_buf();
    std::thread::spawn(move || {
        let _ = sender.send(assess(&path, "hash"));
    });
    let readiness = receiver
        .recv_timeout(Duration::from_secs(10))
        .map_err(|_| "a FIFO in place of the heartbeat hung the read")?;
    assert_eq!(readiness, Readiness::Degraded);
    Ok(())
}
