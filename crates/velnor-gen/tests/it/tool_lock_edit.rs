// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fmt::Write;
use velnor_model::{RepoPath, RepoView};

type TestResult = Result<(), Box<dyn Error>>;

pub(crate) fn rekey_lock(view: &mut RepoView, from: &str, to: &str) -> TestResult {
    let lock = RepoPath::new("mise.lock")?;
    let text = String::from_utf8(view.files.get(&lock).ok_or("no mise.lock")?.clone())?;
    view.files.insert(lock, text.replace(from, to).into_bytes());
    Ok(())
}

pub(crate) fn append_lock_rows(view: &mut RepoView, key: &str, version: &str) -> TestResult {
    let lock = RepoPath::new("mise.lock")?;
    let mut text = String::from_utf8(view.files.get(&lock).ok_or("no mise.lock")?.clone())?;
    write!(
        text,
        "\n[[tools.\"{key}\"]]\nversion = \"{version}\"\n\n[tools.\"{key}\".\"platforms.linux-x64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n\n[tools.\"{key}\".\"platforms.linux-arm64\"]\nurl = \"https://example.invalid/tool\"\nchecksum = \"sha256:abcd\"\n"
    )?;
    view.files.insert(lock, text.into_bytes());
    Ok(())
}
