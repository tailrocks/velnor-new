// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

pub(crate) type TestResult<T = ()> = Result<T, Box<dyn Error>>;

pub(crate) fn write(root: &Path, rel: &str, bytes: &[u8]) -> TestResult {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(path, bytes)?;
    Ok(())
}

fn kind(meta: &fs::Metadata) -> u8 {
    let file_type = meta.file_type();
    if file_type.is_symlink() {
        0
    } else if file_type.is_dir() {
        1
    } else if file_type.is_file() {
        2
    } else {
        3
    }
}

pub(crate) fn assert_trees_equal(src: &Path, dst: &Path) -> TestResult {
    let left = fs::symlink_metadata(src)?;
    let right = fs::symlink_metadata(dst)?;
    assert_eq!(kind(&left), kind(&right), "{}", src.display());
    if left.file_type().is_symlink() {
        assert_eq!(
            fs::read_link(src)?,
            fs::read_link(dst)?,
            "{}",
            src.display()
        );
        return Ok(());
    }
    assert_eq!(
        left.permissions().mode(),
        right.permissions().mode(),
        "mode {}",
        src.display()
    );
    assert_eq!(
        left.modified()?,
        right.modified()?,
        "mtime {}",
        src.display()
    );
    if left.is_dir() {
        let mut names: Vec<_> = fs::read_dir(src)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<Result<_, _>>()?;
        let mut other: Vec<_> = fs::read_dir(dst)?
            .map(|entry| entry.map(|entry| entry.file_name()))
            .collect::<Result<_, _>>()?;
        names.sort();
        other.sort();
        assert_eq!(names, other, "entries {}", src.display());
        for name in names {
            assert_trees_equal(&src.join(&name), &dst.join(&name))?;
        }
    } else {
        assert_eq!(fs::read(src)?, fs::read(dst)?, "content {}", src.display());
    }
    Ok(())
}

pub(crate) fn sorted_names(dir: &Path) -> TestResult<Vec<String>> {
    let mut names: Vec<String> = fs::read_dir(dir)?
        .map(|entry| {
            entry?
                .file_name()
                .into_string()
                .map_err(|_| "non-utf8 name".into())
        })
        .collect::<Result<_, Box<dyn Error>>>()?;
    names.sort();
    Ok(names)
}

#[cfg(target_os = "linux")]
pub(crate) fn fs_reflinks(path: &Path) -> TestResult<bool> {
    let stats = rustix::fs::statfs(path)?;
    let magic = u64::try_from(stats.f_type).unwrap_or(0);
    match magic {
        0x5846_5342 | 0x9123_683E => Ok(true),
        0xEF53 | 0x0102_1994 => Ok(false),
        other => Err(format!("unknown filesystem magic {other:#x} at {}", path.display()).into()),
    }
}

#[cfg(target_os = "macos")]
pub(crate) fn fs_reflinks(path: &Path) -> TestResult<bool> {
    let stats = rustix::fs::statfs(path)?;
    let name: String = stats
        .f_fstypename
        .iter()
        .map(|byte| char::from(byte.cast_unsigned()))
        .take_while(|letter| *letter != '\0')
        .collect();
    match name.as_str() {
        "apfs" => Ok(true),
        "hfs" | "nfs" | "tmpfs" | "exfat" | "msdos" | "ufs" => Ok(false),
        other => Err(format!("unknown filesystem {other:?} at {}", path.display()).into()),
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(crate) fn fs_reflinks(_path: &Path) -> TestResult<bool> {
    Err("reflink capability detection is unsupported on this platform".into())
}
