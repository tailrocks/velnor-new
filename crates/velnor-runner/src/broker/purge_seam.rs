// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[cfg(feature = "test-support")]
use std::ffi::OsStr;
#[cfg(feature = "test-support")]
use std::path::{Path, PathBuf};
#[cfg(feature = "test-support")]
use std::time::Duration;

#[cfg(feature = "test-support")]
fn wait(marker: &Path, only_if_absent: bool) {
    if only_if_absent && marker.exists() {
        return;
    }
    if std::fs::write(marker, b"").is_err() {
        return;
    }
    while marker.exists() {
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(feature = "test-support")]
fn pause(variable: &str) {
    let Some(marker) = std::env::var_os(variable) else {
        return;
    };
    wait(&PathBuf::from(marker), true);
}

#[cfg(feature = "test-support")]
pub(super) fn pause_purge(name: &OsStr) {
    if std::env::var_os("VELNOR_TEST_PURGE_PAUSE_NAME").as_deref() != Some(name) {
        return;
    }
    let Some(marker) = std::env::var_os("VELNOR_TEST_PURGE_PAUSE_MARKER") else {
        return;
    };
    wait(&PathBuf::from(marker), false);
}

#[cfg(feature = "test-support")]
pub(super) fn pause_hoist() {
    pause("VELNOR_TEST_PURGE_HOIST_STALL");
}

#[cfg(feature = "test-support")]
pub(super) fn pause_rename() {
    pause("VELNOR_TEST_PURGE_RENAME_STALL");
}

#[cfg(not(feature = "test-support"))]
pub(super) fn pause_purge(_name: &std::ffi::OsStr) {}

#[cfg(not(feature = "test-support"))]
pub(super) fn pause_hoist() {}

#[cfg(not(feature = "test-support"))]
pub(super) fn pause_rename() {}
