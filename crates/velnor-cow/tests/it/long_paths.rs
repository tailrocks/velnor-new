// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::ffi::{CStr, CString};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Command;

use rustix::fd::OwnedFd;
use rustix::fs::{CWD, Mode, OFlags, mkdirat, openat, symlinkat};

use velnor_cow::{CowEngine, CowError, CowPolicy, ReceiptV3};

use crate::support::TestResult;

#[cfg(target_os = "macos")]
const DEPTH: usize = 230;
#[cfg(not(target_os = "macos"))]
const DEPTH: usize = 540;
const COMPONENT: &str = "dddddddddd";

struct ChainCleanup {
    root: PathBuf,
    depth: usize,
    link_depth: Option<usize>,
}

impl Drop for ChainCleanup {
    fn drop(&mut self) {
        let _ = cleanup_script(&self.root, self.depth, self.link_depth);
    }
}

fn descend(depth: usize) -> String {
    format!("for (1..{depth}) {{ chdir \"{COMPONENT}\" or die \"cd: $!\" }}\n")
}

fn clear_link_flags() -> &'static str {
    if cfg!(target_os = "macos") {
        "system(\"chflags -h nouchg link 2>/dev/null\"); unlink \"link\";\n"
    } else {
        "unlink \"link\";\n"
    }
}

fn cleanup_script(root: &Path, depth: usize, link_depth: Option<usize>) -> std::io::Result<bool> {
    let mut script = descend(depth);
    script.push_str("unlink \"pipe\", \"leaf.txt\";\n");
    for level in (1..=depth).rev() {
        if link_depth == Some(level) {
            script.push_str(clear_link_flags());
        }
        script.push_str("chdir \"..\" or die \"up: $!\";\n");
        script.push_str("rmdir \"");
        script.push_str(COMPONENT);
        script.push_str("\" or die \"rmdir: $!\";\n");
    }
    Ok(Command::new("/usr/bin/perl")
        .arg("-e")
        .arg(script)
        .current_dir(root)
        .status()?
        .success())
}

fn remove_chain(root: &Path, depth: usize, link_depth: Option<usize>) -> TestResult {
    assert!(
        cleanup_script(root, depth, link_depth)?,
        "deep cleanup failed for {}",
        root.display()
    );
    Ok(())
}

fn run_at_depth(root: &Path, depth: usize, command: &str) -> TestResult<String> {
    let script = format!("{}{command}\n", descend(depth));
    let output = Command::new("/usr/bin/perl")
        .arg("-e")
        .arg(script)
        .current_dir(root)
        .output()?;
    assert!(
        output.status.success(),
        "deep command `{command}` failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

fn build_chain(root: &Path, levels: usize) -> TestResult<OwnedFd> {
    let name = CString::new(COMPONENT)?;
    let mut fd = openat(
        CWD,
        root,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )?;
    for _ in 0..levels {
        mkdirat(&fd, name.as_c_str(), Mode::from_raw_mode(0o700))?;
        fd = openat(
            &fd,
            name.as_c_str(),
            OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
            Mode::empty(),
        )?;
    }
    Ok(fd)
}

fn write_leaf(dir: &OwnedFd, name: &CStr, bytes: &[u8]) -> TestResult {
    let fd = openat(
        dir,
        name,
        OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC,
        Mode::from_raw_mode(0o600),
    )?;
    std::fs::File::from(fd).write_all(bytes)?;
    Ok(())
}

fn deep_rel(leaf: &str) -> PathBuf {
    let mut path = PathBuf::new();
    for _ in 0..DEPTH {
        path.push(COMPONENT);
    }
    path.push(leaf);
    path
}

#[test]
fn clone_tree_clones_a_valid_tree_beyond_path_max() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    fs::create_dir(&src)?;
    let _src_cleanup = ChainCleanup {
        root: src.clone(),
        depth: DEPTH,
        link_depth: Some(DEPTH),
    };
    {
        let deep = build_chain(&src, DEPTH)?;
        write_leaf(&deep, c"leaf.txt", b"leaf")?;
        symlinkat(c"leaf.txt", &deep, c"link")?;
    }
    if cfg!(target_os = "macos") {
        run_at_depth(
            &src,
            DEPTH,
            "system(\"chflags\", \"-h\", \"uchg\", \"link\") == 0 or die \"chflags\"",
        )?;
    }
    let dst = base.join("dst");
    let report = CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, 4)?;
    let _dst_cleanup = ChainCleanup {
        root: dst.clone(),
        depth: DEPTH,
        link_depth: Some(DEPTH),
    };
    assert_eq!(report.dirs, DEPTH as u64);
    assert_eq!(report.files_cloned + report.files_copied, 1);
    assert_eq!(report.symlinks, 1);
    assert_eq!(ReceiptV3::of_tree(&src)?, ReceiptV3::of_tree(&dst)?);
    if cfg!(target_os = "macos") {
        assert!(run_at_depth(&src, DEPTH, "print qx{ls -lO link}")?.contains("uchg"));
        assert!(!run_at_depth(&dst, DEPTH, "print qx{ls -lO link}")?.contains("uchg"));
    }
    remove_chain(&src, DEPTH, Some(DEPTH))?;
    remove_chain(&dst, DEPTH, Some(DEPTH))?;
    Ok(())
}

#[test]
fn failed_clone_of_a_tree_beyond_path_max_removes_the_destination() -> TestResult {
    let dir = tempfile::tempdir()?;
    let base = dir.path();
    let src = base.join("src");
    fs::create_dir(&src)?;
    let _src_cleanup = ChainCleanup {
        root: src.clone(),
        depth: DEPTH,
        link_depth: Some(DEPTH - 1),
    };
    {
        let parent = build_chain(&src, DEPTH - 1)?;
        symlinkat(c"leaf.txt", &parent, c"link")?;
        let last = CString::new(COMPONENT)?;
        mkdirat(&parent, last.as_c_str(), Mode::from_raw_mode(0o700))?;
        #[cfg(not(target_os = "macos"))]
        {
            let deep = openat(
                &parent,
                last.as_c_str(),
                OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                Mode::empty(),
            )?;
            rustix::fs::mkfifoat(&deep, c"pipe", Mode::from_raw_mode(0o644))?;
        }
    }
    if cfg!(target_os = "macos") {
        run_at_depth(
            &src,
            DEPTH - 1,
            "system(\"chflags\", \"-h\", \"uchg\", \"link\") == 0 or die \"chflags\"",
        )?;
        run_at_depth(
            &src,
            DEPTH,
            "system(\"mkfifo\", \"pipe\") == 0 or die \"mkfifo\"",
        )?;
    }
    let expected = deep_rel("pipe");
    for jobs in [1usize, 4] {
        let dst = base.join(format!("dst-{jobs}"));
        match CowEngine::clone_tree(&src, &dst, CowPolicy::Fallback, jobs) {
            Err(CowError::UnsupportedEntry { path }) => assert_eq!(path, expected, "jobs={jobs}"),
            other => panic!("expected UnsupportedEntry for jobs={jobs}, got {other:?}"),
        }
        assert!(
            fs::symlink_metadata(&dst).is_err(),
            "destination left behind for jobs={jobs}"
        );
    }
    remove_chain(&src, DEPTH, Some(DEPTH - 1))?;
    Ok(())
}
