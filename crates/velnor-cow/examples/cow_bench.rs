// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, File, Permissions};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use velnor_cow::{CowEngine, CowPolicy};

type BenchResult<T = ()> = Result<T, Box<dyn Error>>;

const SMALL_DIRS: usize = 4;
const SMALL_FILES: usize = 5;
const LARGE_DIRS: usize = 100;
const LARGE_FILES: usize = 20;
const COW_JOBS: usize = 4;
const COPY_BUFFER: usize = 1024 * 1024;
const EXTENT_FILE_BYTES: u64 = 128 * 1024 * 1024;

struct Layout {
    dirs: usize,
    files: usize,
    bytes: u64,
}

#[derive(Default)]
struct Samples {
    times_ms: Vec<f64>,
    errors: u64,
    cp_invocations: u64,
}

struct Env {
    shim_path: OsString,
    cp_log: PathBuf,
}

fn main() -> BenchResult {
    let rounds = rounds_from_args()?;
    let base = scratch_dir()?;
    let result = run(&base, rounds);
    let _ = fs::remove_dir_all(&base);
    result
}

fn rounds_from_args() -> BenchResult<usize> {
    match env::args().nth(1) {
        None => Ok(7),
        Some(text) => Ok(text.parse()?),
    }
}

fn scratch_dir() -> BenchResult<PathBuf> {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let path = env::temp_dir().join(format!("velnor-cow-bench-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&path)?;
    Ok(path)
}

fn run(base: &Path, rounds: usize) -> BenchResult {
    let real_cp = real_cp()?;
    let env = make_shim(base, &real_cp)?;
    let small_src = base.join("small-src");
    let large_src = base.join("large-src");
    let small = build_tree(&small_src, SMALL_DIRS, SMALL_FILES, 0)?;
    let large = build_tree(&large_src, LARGE_DIRS, LARGE_FILES, 1)?;
    let small_report = measure(base, &env, &small_src, &small, rounds, "small")?;
    let large_report = measure(base, &env, &large_src, &large, rounds, "large")?;
    let shared = shared_extents(base)?;
    let fs = filesystem_name(base)?;
    println!(
        "{{\"host\":{{\"os\":\"{}\",\"fs\":\"{fs}\",\"cow_jobs\":{COW_JOBS},\"rounds\":{rounds}}},\"small\":{small_report},\"large\":{large_report},\"shared_extents\":{shared}}}",
        env::consts::OS
    );
    Ok(())
}

fn real_cp() -> BenchResult<PathBuf> {
    ["/bin/cp", "/usr/bin/cp"]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .ok_or_else(|| "no system cp found".into())
}

fn make_shim(base: &Path, real_cp: &Path) -> BenchResult<Env> {
    let shim_dir = base.join("bin");
    fs::create_dir_all(&shim_dir)?;
    let cp_log = base.join("cp.log");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$COW_BENCH_CP_LOG\"\nexec \"{}\" \"$@\"\n",
        real_cp.display()
    );
    let shim = shim_dir.join("cp");
    fs::write(&shim, script)?;
    fs::set_permissions(&shim, Permissions::from_mode(0o755))?;
    let existing = env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![shim_dir];
    paths.extend(env::split_paths(&existing));
    let shim_path = env::join_paths(paths)?;
    Ok(Env { shim_path, cp_log })
}

fn build_tree(root: &Path, dirs: usize, files: usize, salt: u64) -> BenchResult<Layout> {
    let mut bytes = 0_u64;
    for directory in 0..dirs {
        let dir = root.join(format!("d{directory:03}"));
        fs::create_dir_all(&dir)?;
        for file in 0..files {
            let index = u64::try_from(directory * files + file).unwrap_or(0);
            let size = 4096 + ((index + salt) % 9) * 4096;
            let body = payload(index, size);
            fs::write(dir.join(format!("f{file:02}.bin")), &body)?;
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

fn tree_digest(root: &Path) -> BenchResult<String> {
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

fn measure(
    base: &Path,
    env: &Env,
    src: &Path,
    layout: &Layout,
    rounds: usize,
    name: &str,
) -> BenchResult<String> {
    let expected = tree_digest(src)?;
    let mut cp = Samples::default();
    let mut cow = Samples::default();
    let mut outputs_equal = true;
    for round in 0..rounds {
        for side in 0..2 {
            let dst = base.join(format!("{name}-{side}-{round}"));
            let before = cp_lines(env)?;
            let started = Instant::now();
            let outcome = if side == 0 {
                run_cp(env, src, &dst)
            } else {
                CowEngine::clone_tree(src, &dst, CowPolicy::Fallback, COW_JOBS)
                    .map(|_| ())
                    .map_err(|error| error.to_string().into())
            };
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            let invocations = cp_lines(env)?.saturating_sub(before);
            let samples = if side == 0 { &mut cp } else { &mut cow };
            samples.times_ms.push(elapsed);
            samples.cp_invocations += u64::try_from(invocations).unwrap_or(0);
            match outcome {
                Ok(()) => {
                    if tree_digest(&dst)? != expected {
                        outputs_equal = false;
                        samples.errors += 1;
                    }
                }
                Err(_) => samples.errors += 1,
            }
            let _ = fs::remove_dir_all(&dst);
        }
    }
    Ok(format!(
        "{{\"files\":{},\"bytes\":{},\"cp\":{},\"velnor_cow\":{},\"outputs_equal\":{outputs_equal},\"speedup_median\":{:.2}}}",
        layout.dirs * layout.files,
        layout.bytes,
        samples_json(&cp),
        samples_json(&cow),
        median(&cp.times_ms) / median(&cow.times_ms).max(f64::EPSILON)
    ))
}

fn cp_lines(env: &Env) -> BenchResult<usize> {
    match fs::read_to_string(&env.cp_log) {
        Ok(text) => Ok(text.lines().count()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error.into()),
    }
}

fn run_cp(env: &Env, src: &Path, dst: &Path) -> BenchResult {
    let args = cp_args();
    let status = Command::new("cp")
        .args(&args)
        .arg(src)
        .arg(dst)
        .env("PATH", &env.shim_path)
        .env("COW_BENCH_CP_LOG", &env.cp_log)
        .status()?;
    if !status.success() {
        return Err(format!("cp exited with {status}").into());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn cp_args() -> Vec<&'static str> {
    vec!["-cRp"]
}

#[cfg(not(target_os = "macos"))]
fn cp_args() -> Vec<&'static str> {
    vec!["-a", "--reflink=auto"]
}

fn median(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    sorted[sorted.len() / 2]
}

fn samples_json(samples: &Samples) -> String {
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
        "{{\"median_ms\":{:.3},\"min_ms\":{:.3},\"max_ms\":{:.3},\"samples_ms\":[{}],\"errors\":{},\"cp_invocations\":{}}}",
        median(&samples.times_ms),
        min,
        max,
        list.join(","),
        samples.errors,
        samples.cp_invocations
    )
}

fn shared_extents(base: &Path) -> BenchResult<String> {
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
    let blocks = u64::try_from(stats.f_bavail).unwrap_or(0);
    Ok(block.saturating_mul(blocks))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn free_bytes(_path: &Path) -> BenchResult<u64> {
    Err("free space measurement is unsupported on this platform".into())
}

#[cfg(target_os = "macos")]
fn filesystem_name(path: &Path) -> BenchResult<String> {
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
fn filesystem_name(path: &Path) -> BenchResult<String> {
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
fn filesystem_name(_path: &Path) -> BenchResult<String> {
    Ok("unknown".to_owned())
}
