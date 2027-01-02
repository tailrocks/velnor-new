// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#![cfg(target_os = "macos")]

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use velnor_cow::{CowEngine, CowError, CowPolicy};

use crate::support::{TestResult, make_fifo, write};

struct ClearFlag {
    path: PathBuf,
    clear: String,
    follow: bool,
}

impl Drop for ClearFlag {
    fn drop(&mut self) {
        let mut command = Command::new("chflags");
        if !self.follow {
            command.arg("-h");
        }
        let _ = command.arg(&self.clear).arg(&self.path).status();
    }
}

fn set_flag(path: &Path, flag: &str, follow: bool) -> TestResult<ClearFlag> {
    let mut command = Command::new("chflags");
    if !follow {
        command.arg("-h");
    }
    let status = command.arg(flag).arg(path).status()?;
    assert!(
        status.success(),
        "chflags {flag} failed for {}",
        path.display()
    );
    Ok(ClearFlag {
        path: path.to_path_buf(),
        clear: format!("no{flag}"),
        follow,
    })
}

fn has_flag(path: &Path, flag: &str) -> TestResult<bool> {
    let output = Command::new("ls").arg("-lO").arg(path).output()?;
    assert!(output.status.success(), "ls failed for {}", path.display());
    Ok(String::from_utf8_lossy(&output.stdout).contains(flag))
}

#[test]
fn clone_tree_clears_uchg_from_cloned_files_and_keeps_the_source_flag() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let (src, dst) = (base.join("src"), base.join("dst"));
    write(&src, "locked.txt", b"locked payload")?;
    let _guard = set_flag(&src.join("locked.txt"), "uchg", true)?;

    let report = CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 2)?;
    assert_eq!(report.files_cloned + report.files_copied, 1);
    assert_eq!(fs::read(dst.join("locked.txt"))?, b"locked payload");
    assert!(!has_flag(&dst.join("locked.txt"), "uchg")?);
    assert!(has_flag(&src.join("locked.txt"), "uchg")?);
    fs::write(dst.join("locked.txt"), b"rewritten")?;
    fs::remove_file(dst.join("locked.txt"))?;
    Ok(())
}

#[test]
fn failed_clone_removes_cloned_uchg_entries_and_reports_the_original_error() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let (src, dst) = (base.join("src"), base.join("dst"));
    write(&src, "locked.txt", b"locked payload")?;
    let _file_guard = set_flag(&src.join("locked.txt"), "uchg", true)?;
    symlink("locked.txt", src.join("link"))?;
    let _link_guard = set_flag(&src.join("link"), "uchg", false)?;
    write(&src, "nested/keep.txt", b"keep")?;
    make_fifo(&src.join("nested/pipe"))?;

    match CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 4) {
        Err(CowError::UnsupportedEntry { path }) => assert_eq!(path, Path::new("nested/pipe")),
        other => panic!("expected UnsupportedEntry, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&dst).is_err());
    assert_eq!(fs::read(src.join("locked.txt"))?, b"locked payload");
    assert!(has_flag(&src.join("locked.txt"), "uchg")?);
    assert!(has_flag(&src.join("link"), "uchg")?);
    Ok(())
}

#[test]
fn clone_tree_clears_uappnd_from_cloned_files_and_keeps_the_source_flag() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let (src, dst) = (base.join("src"), base.join("dst"));
    write(&src, "append.txt", b"append payload")?;
    let _guard = set_flag(&src.join("append.txt"), "uappnd", true)?;

    let report = CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 2)?;
    assert_eq!(report.files_cloned + report.files_copied, 1);
    assert_eq!(fs::read(dst.join("append.txt"))?, b"append payload");
    assert!(!has_flag(&dst.join("append.txt"), "uappnd")?);
    assert!(has_flag(&src.join("append.txt"), "uappnd")?);
    fs::write(dst.join("append.txt"), b"rewritten")?;
    fs::remove_file(dst.join("append.txt"))?;
    Ok(())
}

#[test]
fn failed_clone_removes_cloned_uappnd_entries_and_reports_the_original_error() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let (src, dst) = (base.join("src"), base.join("dst"));
    write(&src, "append.txt", b"append payload")?;
    let _file_guard = set_flag(&src.join("append.txt"), "uappnd", true)?;
    symlink("append.txt", src.join("link"))?;
    let _link_guard = set_flag(&src.join("link"), "uappnd", false)?;
    write(&src, "nested/keep.txt", b"keep")?;
    make_fifo(&src.join("nested/pipe"))?;

    match CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 4) {
        Err(CowError::UnsupportedEntry { path }) => assert_eq!(path, Path::new("nested/pipe")),
        other => panic!("expected UnsupportedEntry, got {other:?}"),
    }
    assert!(fs::symlink_metadata(&dst).is_err());
    assert_eq!(fs::read(src.join("append.txt"))?, b"append payload");
    assert!(has_flag(&src.join("append.txt"), "uappnd")?);
    assert!(has_flag(&src.join("link"), "uappnd")?);
    Ok(())
}
