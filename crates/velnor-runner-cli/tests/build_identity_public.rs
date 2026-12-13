// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::io::{BufRead, BufReader};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[test]
fn build_identity_is_visible_on_version_status_and_daemon_start() -> Result<(), Box<dyn Error>> {
    let commit = option_env!("VELNOR_COMMIT").unwrap_or("unknown");
    let version = format!("{} ({commit})", env!("CARGO_PKG_VERSION"));
    let binary = env!("CARGO_BIN_EXE_velnor-host");
    let state = tempfile::tempdir()?;
    let mut command = Command::new(binary);
    command.env("VELNOR_COMMIT", commit);

    let output = command.arg("--version").output()?;
    assert!(output.status.success());
    let version_output = String::from_utf8(output.stdout)?;
    assert!(version_output.contains(env!("CARGO_PKG_VERSION")));
    assert!(version_output.contains(commit));

    let output = Command::new(binary)
        .env("VELNOR_COMMIT", commit)
        .arg("--state")
        .arg(state.path())
        .args(["status", "--json"])
        .output()?;
    assert!(output.status.success());
    let status: serde_json::Value = serde_json::from_slice(&output.stdout)?;
    assert!(status["state"].is_string());
    assert_eq!(status["version"], version);

    let mut child = ChildGuard(
        Command::new(binary)
            .env("VELNOR_COMMIT", commit)
            .arg("--state")
            .arg(state.path())
            .args(["daemon", "run"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?,
    );
    let stdout = child.0.stdout.take().ok_or("daemon stdout was not piped")?;
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let mut startup = String::new();
        let result = BufReader::new(stdout)
            .read_line(&mut startup)
            .map(|_| startup);
        let _ = sender.send(result);
    });
    let startup = receiver.recv_timeout(Duration::from_secs(10))??;
    assert_eq!(startup, format!("velnor-host {version} starting\n"));
    Ok(())
}
