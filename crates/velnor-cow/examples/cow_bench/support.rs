// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::Path;
#[cfg(target_os = "macos")]
use std::process::Command;
use std::time::Duration;

use velnor_cow::{CowEngine, CowPolicy};

use super::COW_JOBS;

type BenchResult<T = ()> = Result<T, Box<dyn Error>>;

const COPY_BUFFER: usize = 1024 * 1024;
const EXTENT_FILE_BYTES: u64 = 128 * 1024 * 1024;

pub(super) fn shared_extents(base: &Path) -> BenchResult<String> {
    let extent_src = base.join("extent-src");
    fs::create_dir_all(&extent_src)?;
    let bytes = write_zero_file(&extent_src.join("large.bin"), EXTENT_FILE_BYTES)?;
    let clone_dst = base.join("extent-clone");
    let copy_dst = base.join("extent-copy");
    let before_clone = free_bytes(base)?;
    CowEngine::clone_tree(&extent_src, &clone_dst, CowPolicy::Fallback, COW_JOBS)?;
    std::thread::sleep(Duration::from_millis(300));
    let after_clone = free_bytes(base)?;
    let _ = fs::remove_dir_all(&clone_dst);
    std::thread::sleep(Duration::from_millis(300));
    let before_copy = free_bytes(base)?;
    copy_tree(&extent_src, &copy_dst)?;
    std::thread::sleep(Duration::from_millis(300));
    let after_copy = free_bytes(base)?;
    let _ = fs::remove_dir_all(&copy_dst);
    let _ = fs::remove_dir_all(&extent_src);
    let clone_delta = before_clone.saturating_sub(after_clone);
    let copy_delta = before_copy.saturating_sub(after_copy);
    let shared = clone_delta.saturating_mul(4) < copy_delta && copy_delta > 0;
    Ok(format!(
        "{{\"bytes\":{bytes},\"clone_free_delta_bytes\":{clone_delta},\"copy_free_delta_bytes\":{copy_delta},\"shared\":{shared}}}"
    ))
}

fn write_zero_file(path: &Path, bytes: u64) -> BenchResult<u64> {
    let mut file = File::create(path)?;
    let zeros = vec![0_u8; COPY_BUFFER];
    let mut remaining = bytes;
    while remaining > 0 {
        let chunk =
            usize::try_from(remaining.min(u64::try_from(COPY_BUFFER).unwrap_or(0))).unwrap_or(0);
        file.write_all(&zeros[..chunk])?;
        remaining -= u64::try_from(chunk).unwrap_or(0);
    }
    file.sync_all()?;
    Ok(bytes)
}

fn copy_tree(src: &Path, dst: &Path) -> BenchResult {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if from.is_dir() {
            copy_tree(&from, &to)?;
        } else {
            copy_bytes(&from, &to)?;
        }
    }
    Ok(())
}

fn copy_bytes(from: &Path, to: &Path) -> BenchResult {
    let mut reader = File::open(from)?;
    let mut writer = File::create(to)?;
    let mut buffer = vec![0; COPY_BUFFER];
    loop {
        let read = reader.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        writer.write_all(&buffer[..read])?;
    }
    writer.flush()?;
    Ok(())
}

#[cfg(target_os = "macos")]
fn free_bytes(path: &Path) -> BenchResult<u64> {
    let stats = rustix::fs::statfs(path)?;
    let block = u64::from(stats.f_bsize);
    Ok(block.saturating_mul(stats.f_bavail))
}

#[cfg(target_os = "linux")]
fn free_bytes(path: &Path) -> BenchResult<u64> {
    let stats = rustix::fs::statfs(path)?;
    let block = u64::try_from(stats.f_bsize).unwrap_or(0);
    Ok(block.saturating_mul(stats.f_bavail))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn free_bytes(_path: &Path) -> BenchResult<u64> {
    Err("free space measurement is unsupported on this platform".into())
}

#[cfg(target_os = "macos")]
pub(super) fn filesystem_name(path: &Path) -> BenchResult<String> {
    let stats = rustix::fs::statfs(path)?;
    let name: String = stats
        .f_fstypename
        .iter()
        .map(|byte| char::from(byte.cast_unsigned()))
        .take_while(|letter| *letter != '\0')
        .collect();
    Ok(name)
}

#[cfg(target_os = "linux")]
pub(super) fn filesystem_name(path: &Path) -> BenchResult<String> {
    let stats = rustix::fs::statfs(path)?;
    let magic = u64::try_from(stats.f_type).unwrap_or(0);
    let name = match magic {
        0x5846_5342 => "xfs",
        0x9123_683E => "btrfs",
        0xEF53 => "ext4",
        0x0102_1994 => "tmpfs",
        _ => "unknown",
    };
    Ok(name.to_owned())
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
pub(super) fn filesystem_name(_path: &Path) -> BenchResult<String> {
    Ok("unknown".to_owned())
}

pub(super) fn load_average() -> (Option<f64>, Option<f64>, Option<f64>) {
    #[cfg(target_os = "linux")]
    {
        match fs::read_to_string("/proc/loadavg") {
            Ok(text) => parse_load(&text),
            Err(_) => (None, None, None),
        }
    }
    #[cfg(target_os = "macos")]
    {
        match Command::new("sysctl").args(["-n", "vm.loadavg"]).output() {
            Ok(output) if output.status.success() => {
                parse_load(&String::from_utf8_lossy(&output.stdout))
            }
            _ => (None, None, None),
        }
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos")))]
    {
        (None, None, None)
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn parse_load(text: &str) -> (Option<f64>, Option<f64>, Option<f64>) {
    let values: Vec<f64> = text
        .split(|letter: char| !(letter.is_ascii_digit() || letter == '.'))
        .filter(|part| !part.is_empty())
        .filter_map(|part| part.parse::<f64>().ok())
        .collect();
    (
        values.first().copied(),
        values.get(1).copied(),
        values.get(2).copied(),
    )
}
