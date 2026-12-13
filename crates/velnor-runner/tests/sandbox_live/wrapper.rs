// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub(super) const CONNTRACK: &str = "/usr/sbin/conntrack";

pub(super) struct Wrapped {
    directory: PathBuf,
}

impl Wrapped {
    pub(super) fn over_conntrack(directory: &Path, before: &str) -> Self {
        while Command::new("/usr/bin/umount")
            .args(["-l", CONNTRACK])
            .status()
            .is_ok_and(|status| status.success())
        {}
        assert!(std::fs::create_dir_all(directory).is_ok());
        let fresh = directory.join("conntrack.new");
        assert!(std::fs::copy(CONNTRACK, &fresh).is_ok());
        assert!(std::fs::rename(&fresh, directory.join("conntrack")).is_ok());
        let wrapper = directory.join("wrapper");
        let script = format!(
            "#!/bin/sh\n{before}\nexec {dir}/conntrack \"$@\"\n",
            dir = directory.display()
        );
        assert!(std::fs::write(&wrapper, script).is_ok());
        assert!(std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).is_ok());
        let mounted = Command::new("/usr/bin/mount")
            .arg("--bind")
            .arg(&wrapper)
            .arg(CONNTRACK)
            .status();
        assert!(mounted.is_ok_and(|status| status.success()), "mount");
        Self {
            directory: directory.to_path_buf(),
        }
    }

    pub(super) fn directory(&self) -> &Path {
        &self.directory
    }
}

impl Drop for Wrapped {
    fn drop(&mut self) {
        let _ = Command::new("/usr/bin/umount")
            .args(["-l", CONNTRACK])
            .status();
    }
}
