// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub(crate) fn proxies(home: &Path) {
    let bin = home.join(".cargo/bin");
    fs::create_dir_all(&bin).unwrap_or_else(|e| unreachable!("{e}"));
    for name in ["rustup", "cargo"] {
        fs::write(bin.join(name), format!("{name} proxy")).unwrap_or_else(|e| unreachable!("{e}"));
        fs::set_permissions(bin.join(name), fs::Permissions::from_mode(0o755))
            .unwrap_or_else(|e| unreachable!("{e}"));
    }
}

pub(crate) fn rust_tools(home: &Path) {
    let toolchain = home.join(".rustup/toolchains/stable");
    fs::create_dir_all(&toolchain).unwrap_or_else(|e| unreachable!("{e}"));
    fs::write(toolchain.join("rustc"), "rustc").unwrap_or_else(|e| unreachable!("{e}"));
    proxies(home);
}
