// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

static SWAPPED: AtomicBool = AtomicBool::new(false);
static CONFIGURED: OnceLock<Option<(PathBuf, PathBuf)>> = OnceLock::new();

fn configured() -> Option<&'static (PathBuf, PathBuf)> {
    CONFIGURED
        .get_or_init(|| {
            Some((
                PathBuf::from(std::env::var_os("VELNOR_TEST_SWAP_COMPONENT")?),
                PathBuf::from(std::env::var_os("VELNOR_TEST_SWAP_TARGET")?),
            ))
        })
        .as_ref()
}

pub(super) fn before_component(at: &Path) {
    let Some((component, target)) = configured() else {
        return;
    };
    if at != component || SWAPPED.swap(true, Ordering::AcqRel) {
        return;
    }
    let Some(name) = component.file_name() else {
        return;
    };
    let mut moved_name = name.to_os_string();
    moved_name.push(".swapped");
    let moved = component.with_file_name(moved_name);
    if fs::rename(component, moved).is_ok() {
        let _ = symlink(target, component);
    }
}
