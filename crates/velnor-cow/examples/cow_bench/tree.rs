// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

type BenchResult<T = ()> = Result<T, Box<dyn Error>>;

pub(crate) struct Layout {
    dirs: usize,
    files: usize,
    pub(crate) bytes: u64,
}

impl Layout {
    pub(crate) const fn files_total(&self) -> usize {
        self.dirs * self.files
    }
}

#[derive(Default)]
pub(crate) struct Samples {
    pub(crate) times_ms: Vec<f64>,
    pub(crate) errors: u64,
    pub(crate) tool_invocations: u64,
}

pub(crate) fn build_tree(root: &Path, dirs: usize, files: usize, salt: u64) -> BenchResult<Layout> {
    let mut bytes = 0_u64;
    for directory in 0..dirs {
        let dir = root.join(format!("d{directory:03}"));
        fs::create_dir_all(&dir)?;
        for file in 0..files {
            let index = u64::try_from(directory * files + file).unwrap_or(0);
            let size = 4096 + ((index + salt) % 9) * 4096;
            let body = payload(index, size);
            fs::write(dir.join(format!("f{file:03}.bin")), &body)?;
            bytes += u64::try_from(body.len()).unwrap_or(0);
        }
    }
    Ok(Layout { dirs, files, bytes })
}

fn payload(index: u64, size: u64) -> Vec<u8> {
    let mut state = index.wrapping_mul(0x9E37_79B9_7F4A_7C15).wrapping_add(1);
    let mut body = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
    while u64::try_from(body.len()).unwrap_or(0) < size {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        body.extend_from_slice(&state.to_le_bytes());
    }
    body.truncate(usize::try_from(size).unwrap_or(0));
    body
}

pub(crate) fn tree_digest(root: &Path) -> BenchResult<String> {
    let mut hasher = blake3::Hasher::new();
    digest_dir(root, &mut hasher)?;
    Ok(hasher.finalize().to_hex().to_string())
}

fn digest_dir(dir: &Path, hasher: &mut blake3::Hasher) -> BenchResult {
    let mut names: Vec<_> = fs::read_dir(dir)?
        .map(|entry| entry.map(|entry| entry.file_name()))
        .collect::<Result<_, _>>()?;
    names.sort();
    for name in names {
        let path = dir.join(&name);
        hasher.update(name.as_bytes());
        if path.is_dir() {
            hasher.update(b"d");
            digest_dir(&path, hasher)?;
        } else {
            hasher.update(b"f");
            let mut file = File::open(&path)?;
            let mut buffer = vec![0; 64 * 1024];
            loop {
                let read = file.read(&mut buffer)?;
                if read == 0 {
                    break;
                }
                hasher.update(&buffer[..read]);
            }
        }
    }
    Ok(())
}

pub(crate) fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() / 2]
}

pub(crate) fn samples_json(samples: &Samples) -> String {
    let min = samples
        .times_ms
        .iter()
        .copied()
        .fold(f64::INFINITY, f64::min);
    let max = samples
        .times_ms
        .iter()
        .copied()
        .fold(f64::NEG_INFINITY, f64::max);
    let list: Vec<String> = samples
        .times_ms
        .iter()
        .map(|value| format!("{value:.3}"))
        .collect();
    format!(
        "{{\"median_ms\":{:.3},\"min_ms\":{:.3},\"max_ms\":{:.3},\"samples_ms\":[{}],\"errors\":{},\"tool_invocations\":{}}}",
        median(&samples.times_ms),
        min,
        max,
        list.join(","),
        samples.errors,
        samples.tool_invocations
    )
}
