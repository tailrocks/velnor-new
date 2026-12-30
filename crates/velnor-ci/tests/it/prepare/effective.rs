// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::{Command, Output};

use velnor_test_support::{isolate_mise, machine_temporary_mise_links, real_cargo};

fn effective(dir: &Path) -> Output {
    let mut command = Command::new(real_cargo());
    command
        .args(["-Zunstable-options", "config", "get", "profile.dev"])
        .current_dir(dir.join("checkout"))
        .env("CARGO_HOME", dir.join("cargo-home"))
        .env("RUSTC_BOOTSTRAP", "1");
    let output = isolate_mise(&mut command, dir)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        machine_temporary_mise_links(),
        Vec::new(),
        "mise installs point into a temporary directory"
    );
    output
}

pub(super) fn effective_text(dir: &Path) -> String {
    let output = effective(dir);
    if String::from_utf8_lossy(&output.stderr).contains("is not set") {
        return String::new();
    }
    assert!(output.status.success(), "{output:?}");
    String::from_utf8_lossy(&output.stdout).into_owned()
}
