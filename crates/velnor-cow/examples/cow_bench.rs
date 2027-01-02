// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs::{self, Permissions};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

use velnor_cow::{CowEngine, CowPolicy};

#[path = "cow_bench/support.rs"]
mod support;
#[path = "cow_bench/tree.rs"]
mod tree;

use tree::{Layout, Samples, build_tree, median, samples_json, tree_digest};

type BenchResult<T = ()> = Result<T, Box<dyn Error>>;

const COW_JOBS: usize = 4;
const TREES: [(&str, usize, usize, u64); 2] =
    [("files_2500", 50, 50, 0), ("files_10000", 100, 100, 1)];

struct BenchEnv {
    shim_path: OsString,
    tar_log: PathBuf,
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
    let parent = match env::var_os("VELNOR_COW_BENCH_DIR") {
        Some(dir) => PathBuf::from(dir),
        None => env::temp_dir(),
    };
    fs::create_dir_all(&parent)?;
    let path = parent.join(format!("velnor-cow-bench-{}-{stamp}", std::process::id()));
    fs::create_dir_all(&path)?;
    Ok(path)
}

fn real_tar() -> BenchResult<PathBuf> {
    ["/usr/bin/tar", "/bin/tar"]
        .into_iter()
        .map(PathBuf::from)
        .find(|path| path.is_file())
        .ok_or_else(|| "no system tar found".into())
}

fn make_env(base: &Path, real_tar: &Path) -> BenchResult<BenchEnv> {
    let shim_dir = base.join("bin");
    fs::create_dir_all(&shim_dir)?;
    let tar_log = base.join("tar.log");
    let script = format!(
        "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$COW_BENCH_TAR_LOG\"\nexec \"{}\" \"$@\"\n",
        real_tar.display()
    );
    let shim = shim_dir.join("tar");
    fs::write(&shim, script)?;
    fs::set_permissions(&shim, Permissions::from_mode(0o755))?;
    let existing = env::var_os("PATH").unwrap_or_default();
    let mut paths = vec![shim_dir];
    paths.extend(env::split_paths(&existing));
    let shim_path = env::join_paths(paths)?;
    Ok(BenchEnv { shim_path, tar_log })
}

fn run(base: &Path, rounds: usize) -> BenchResult {
    let real_tar = real_tar()?;
    let bench_env = make_env(base, &real_tar)?;
    let mut reports = Vec::new();
    for (name, dirs, files, salt) in TREES {
        let src = base.join(format!("{name}-src"));
        let layout = build_tree(&src, dirs, files, salt)?;
        let archive = base.join(format!("{name}.tar"));
        create_archive(&real_tar, &src, &archive)?;
        let report = measure(base, &bench_env, &src, &archive, &layout, rounds, name)?;
        reports.push(format!("\"{name}\":{report}"));
    }
    let shared = support::shared_extents(base)?;
    let fs = support::filesystem_name(base)?;
    let (load_now, load_five, load_fifteen) = support::load_average();
    println!(
        "{{\"host\":{{\"os\":\"{}\",\"fs\":\"{fs}\",\"cow_jobs\":{COW_JOBS},\"rounds\":{rounds},\"load1\":{},\"load5\":{},\"load15\":{}}},\"trees\":{{{}}},\"shared_extents\":{shared}}}",
        env::consts::OS,
        load_json(load_now),
        load_json(load_five),
        load_json(load_fifteen),
        reports.join(",")
    );
    Ok(())
}

fn load_json(value: Option<f64>) -> String {
    match value {
        Some(number) => format!("{number:.2}"),
        None => "null".to_owned(),
    }
}

fn create_archive(real_tar: &Path, src: &Path, archive: &Path) -> BenchResult {
    let status = Command::new(real_tar)
        .arg("-cf")
        .arg(archive)
        .arg("-C")
        .arg(src)
        .arg(".")
        .status()?;
    if !status.success() {
        return Err(format!("tar create exited with {status}").into());
    }
    Ok(())
}

fn measure(
    base: &Path,
    bench_env: &BenchEnv,
    src: &Path,
    archive: &Path,
    layout: &Layout,
    rounds: usize,
    name: &str,
) -> BenchResult<String> {
    let expected = tree_digest(src)?;
    let mut tar = Samples::default();
    let mut cow = Samples::default();
    let mut outputs_equal = true;
    for round in 0..rounds {
        let order: [usize; 2] = if round % 2 == 0 { [0, 1] } else { [1, 0] };
        for side in order {
            let dst = base.join(format!("{name}-{side}-{round}"));
            let before = tar_lines(bench_env)?;
            let started = Instant::now();
            let outcome = if side == 0 {
                run_tar(bench_env, archive, &dst)
            } else {
                CowEngine::clone_tree(src, &dst, CowPolicy::Fallback, COW_JOBS)
                    .map(|_| ())
                    .map_err(|error| error.to_string().into())
            };
            let elapsed = started.elapsed().as_secs_f64() * 1000.0;
            let invocations = tar_lines(bench_env)?.saturating_sub(before);
            let samples = if side == 0 { &mut tar } else { &mut cow };
            samples.times_ms.push(elapsed);
            samples.tool_invocations += u64::try_from(invocations).unwrap_or(0);
            match outcome {
                Ok(()) => {
                    if tree_digest(&dst)? != expected {
                        outputs_equal = false;
                        samples.errors += 1;
                    }
                }
                Err(_) => samples.errors += 1,
            }
            fs::remove_dir_all(&dst)?;
        }
    }
    Ok(format!(
        "{{\"files\":{},\"bytes\":{},\"tar\":{},\"velnor_cow\":{},\"outputs_equal\":{outputs_equal},\"speedup_median\":{:.2}}}",
        layout.files_total(),
        layout.bytes,
        samples_json(&tar),
        samples_json(&cow),
        median(&tar.times_ms) / median(&cow.times_ms).max(f64::EPSILON)
    ))
}

fn tar_lines(bench_env: &BenchEnv) -> BenchResult<usize> {
    match fs::read_to_string(&bench_env.tar_log) {
        Ok(text) => Ok(text.lines().count()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(error) => Err(error.into()),
    }
}

fn run_tar(bench_env: &BenchEnv, archive: &Path, dst: &Path) -> BenchResult {
    fs::create_dir_all(dst)?;
    let status = Command::new("tar")
        .arg("-xf")
        .arg(archive)
        .arg("-C")
        .arg(dst)
        .env("PATH", &bench_env.shim_path)
        .env("COW_BENCH_TAR_LOG", &bench_env.tar_log)
        .status()?;
    if !status.success() {
        return Err(format!("tar exited with {status}").into());
    }
    Ok(())
}
