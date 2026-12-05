// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::path::Path;
use std::process::Command;

type TestResult = Result<(), Box<dyn Error>>;

pub(crate) fn command(directory: &Path) -> Command {
    let mut command = Command::new(crate::setup_action::program("git"));
    command.current_dir(directory);
    command
}

pub(crate) fn git(directory: &Path, args: &[&str]) -> TestResult {
    let status = command(directory).args(args).status()?;
    assert!(status.success(), "git {args:?}");
    Ok(())
}
