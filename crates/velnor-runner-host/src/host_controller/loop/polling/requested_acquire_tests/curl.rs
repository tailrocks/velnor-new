// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{fs, os::unix::fs::PermissionsExt, path::PathBuf, process::Command};

use super::TestResult;

const CHILD: &str = "VELNOR_REQUESTED_ACQUIRE_FIXTURE";
const MODE: &str = "VELNOR_REQUESTED_ACQUIRE_MODE";
const LOG: &str = "VELNOR_REQUESTED_ACQUIRE_LOG";

pub(super) fn in_child() -> bool {
    std::env::var_os(CHILD).is_some()
}

pub(super) fn rerun(test: &str, mode: &str) -> TestResult<()> {
    rerun_with(test, mode, include_str!("acquire_curl.sh"))
}

pub(super) fn rerun_with(test: &str, mode: &str, script: &str) -> TestResult<()> {
    rerun_with_env(test, mode, script, &[])
}

pub(super) fn rerun_with_env(
    test: &str,
    mode: &str,
    script: &str,
    env: &[(&str, &str)],
) -> TestResult<()> {
    let directory = tempfile::tempdir()?;
    let curl = directory.path().join("curl");
    fs::write(&curl, script)?;
    fs::set_permissions(&curl, fs::Permissions::from_mode(0o700))?;
    let log = directory.path().join("calls");
    let path = std::env::join_paths(std::iter::once(directory.path().to_path_buf()).chain(
        std::env::split_paths(&std::env::var_os("PATH").ok_or("PATH")?),
    ))?;
    let name = test
        .strip_prefix(concat!(env!("CARGO_CRATE_NAME"), "::"))
        .unwrap_or(test);
    let mut command = Command::new(std::env::current_exe()?);
    command
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, directory.path())
        .env(MODE, mode)
        .env(LOG, &log)
        .env("PATH", path);
    for (key, value) in env {
        command.env(key, value);
    }
    let output = command.output()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{stdout}\n{stderr}");
    assert!(stdout.contains("1 passed"), "{stdout}\n{stderr}");
    Ok(())
}

pub(super) fn posts() -> TestResult<Vec<String>> {
    let path = PathBuf::from(std::env::var_os(LOG).ok_or("fixture log")?);
    if !path.exists() {
        return Ok(Vec::new());
    }
    Ok(fs::read_to_string(path)?
        .lines()
        .map(str::to_owned)
        .collect())
}
