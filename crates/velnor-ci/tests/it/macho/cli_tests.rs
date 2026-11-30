// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{ZIG_ARM, ZIG_INTEL, cli, output, path};
use std::{fs, time::Duration};

#[test]
fn cli_validates_files_arguments_and_escapes_paths() {
    let arm = path(ZIG_ARM);
    let result = output(&mut cli(&arm, "arm64", "11.0"));
    let expected = format!(
        "ok: {}: arm64, minos 11.0, signed pages 70\n",
        velnor_ci::escape::inert(&arm.to_string_lossy())
    );
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(result.stdout, expected.as_bytes());
    assert_eq!(result.stderr.as_slice(), b"");
    let intel = path("hello-x86_64-apple-darwin-codesign");
    let result = output(&mut cli(&intel, "x86_64", "11.0"));
    assert_eq!(result.status.code(), Some(0));
    assert_eq!(
        result.stdout,
        format!(
            "ok: {}: x86_64, minos 11.0, signed pages 68\n",
            velnor_ci::escape::inert(&intel.to_string_lossy())
        )
        .as_bytes()
    );
    assert_eq!(result.stderr.as_slice(), b"");
    let result = output(&mut cli(&path(ZIG_INTEL), "x86_64", "11.0"));
    assert_eq!(result.status.code(), Some(0));
    assert!(String::from_utf8_lossy(&result.stdout).ends_with(", minos 11.0, unsigned\n"));
    let dir = crate::scratch_path("velnor-macho", "cli");
    fs::create_dir_all(dir.path()).unwrap_or_else(|e| unreachable!("{e}"));
    let bad = dir.join("bad");
    fs::write(&bad, b"text").unwrap_or_else(|e| unreachable!("{e}"));
    let result = output(&mut cli(&bad, "arm64", "11.0"));
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("not a thin 64-bit"));
    assert_eq!(result.stdout.as_slice(), b"");
    assert_eq!(output(&mut cli(&arm, "bad", "11.0")).status.code(), Some(2));
    for target in ["11", "11.0.1", "9.0"] {
        let result = output(&mut cli(&arm, "arm64", target));
        assert_eq!(result.status.code(), Some(2));
        assert!(String::from_utf8_lossy(&result.stderr).contains(
            "deployment target must be an ASCII MAJOR.MINOR version with major at least 10"
        ));
    }
    let escaped_dir = dir.join("fixture::name");
    std::os::unix::fs::symlink(arm.parent().unwrap_or_else(|| unreachable!()), &escaped_dir)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let escaped = escaped_dir.join(ZIG_ARM);
    let result = output(&mut cli(&escaped, "arm64", "11.0"));
    let stdout = String::from_utf8(result.stdout).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(result.status.code(), Some(0));
    assert!(stdout.contains("fixture%3A%3Aname"));
    assert_eq!(stdout.lines().count(), 1);
    assert!(stdout.ends_with('\n'));
}

#[test]
fn cli_refuses_fifo_without_blocking() {
    let dir = crate::scratch_path("velnor-macho", "fifo");
    fs::create_dir_all(dir.path()).unwrap_or_else(|e| unreachable!("{e}"));
    let fifo = dir.join("fifo");
    crate::support::make_fifo(&fifo);
    let result =
        crate::support::output_within(&mut cli(&fifo, "arm64", "11.0"), Duration::from_secs(3))
            .unwrap_or_else(|| unreachable!("CLI blocked on FIFO"));
    assert_eq!(result.status.code(), Some(1));
}
