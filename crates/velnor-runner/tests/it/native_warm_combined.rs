// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::PermissionsExt as _;
use std::path::Path;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, ensure};
use serde_json::{Value, json};

use crate::exec_support::{Ran, Scratch};
use crate::mise_helpers::{git, job_fixture, manifest};
use crate::mise_index::{Entry, write};
use crate::mise_world::{VERSION, World};
use crate::native_setup_velnor_support::{PIN, platform, populate_cas};

fn read_fixture(path: &Path) -> Result<Value> {
    Ok(serde_json::from_slice(
        &fs::read(path).with_context(|| format!("read {}", path.display()))?,
    )?)
}

fn combined_job(
    world: &World,
    sha: &str,
    server_url: &str,
    digest: &str,
) -> Result<std::path::PathBuf> {
    let template = fs::read_to_string(manifest("fixtures/exec/checkout_depth1.json"))?;
    let mut message: Value = serde_json::from_str(
        &template
            .replace("@SHA@", sha)
            .replace("@SERVER_URL@", server_url),
    )?;
    let checkout_step = message["Steps"][0].clone();
    let setup = read_fixture(&job_fixture("setup_velnor_real_action"))?;
    let mut setup_step = setup["Steps"][0].clone();
    setup_step["Id"] = json!("00000000-0000-0000-0000-000000000002");
    setup_step["Reference"]["Ref"] = json!(PIN);
    let inputs = setup_step["Inputs"]["map"]
        .as_array_mut()
        .context("setup-velnor inputs")?;
    for pair in inputs {
        let key = pair["key"]["lit"].as_str().unwrap_or_default();
        if key == "version" {
            pair["value"]["lit"] = json!(VERSION);
        } else if key == platform().0 {
            pair["value"]["lit"] = json!(digest);
        }
    }
    let mise = read_fixture(&job_fixture("mise_action_ok"))?;
    let mut mise_step = mise["Steps"][0].clone();
    mise_step["Id"] = json!("00000000-0000-0000-0000-000000000003");
    message["Steps"] = json!([checkout_step, setup_step, mise_step]);
    let path = world.root.join("warm-combined.json");
    fs::write(&path, serde_json::to_vec(&message)?)?;
    Ok(path)
}

fn checkout_job(world: &World, sha: &str, server_url: &str) -> Result<std::path::PathBuf> {
    let template = fs::read_to_string(manifest("fixtures/exec/checkout_depth1.json"))?;
    let body = template
        .replace("@SHA@", sha)
        .replace("@SERVER_URL@", server_url);
    let path = world.root.join("cold-checkout.json");
    fs::write(&path, body)?;
    Ok(path)
}

fn guard_log(world: &World) -> std::path::PathBuf {
    world.root.join("warm-exec-guard.log")
}

fn install_guard(world: &World) -> Result<()> {
    let directory = world.root.join("guard-bin");
    fs::create_dir_all(&directory)?;
    for name in [
        "git", "mise", "sh", "bash", "tar", "curl", "wget", "cp", "mv", "rm", "mkdir", "chmod",
        "ln", "python3", "node", "cargo", "rustc", "uname", "cat", "sed", "awk", "grep", "find",
        "xargs",
    ] {
        let path = directory.join(name);
        fs::write(
            &path,
            format!(
                "#!/bin/sh\necho {name} >> '{}'\nexit 1\n",
                guard_log(world).display()
            ),
        )?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

fn run_job(world: &World, job: &Path, scratch: &Scratch, sealed: bool) -> Result<Ran> {
    fs::create_dir_all(scratch.workspace())?;
    fs::create_dir_all(scratch.temp())?;
    fs::create_dir_all(world.home())?;
    fs::create_dir_all(world.root.join("calls"))?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-runner"));
    command
        .arg("exec")
        .arg("--job")
        .arg(job)
        .arg("--workspace")
        .arg(scratch.workspace())
        .arg("--temp")
        .arg(scratch.temp())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("VELNOR_STORE_ROOT", &world.store)
        .env("VELNOR_TEST_MISE_WRITE_DIRS", world.root.join("calls"))
        .env_remove("MISE_TRUSTED_CONFIG_PATHS")
        .env_remove("MISE_YES")
        .env_remove("CARGO_HOME")
        .env_remove("RUSTUP_HOME")
        .env("HOME", world.home())
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1");
    world.declare_host_digest(&mut command)?;
    if sealed {
        let path = format!(
            "{}:{}",
            world.root.join("guard-bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        command.env("PATH", path);
        world.declare_read_only(&mut command);
    }
    World::finish(command.spawn().context("start velnor-runner exec")?)
}

fn prepare(world: &World) -> Result<(std::path::PathBuf, String)> {
    world.init_workspace(true)?;
    let workspace = world.workspace();
    let upstream = world.upstream();
    fs::create_dir_all(&upstream)?;
    git(&upstream, &["init", "--quiet", "--bare"])?;
    let head = git(&workspace, &["rev-parse", "HEAD"])?;
    git(
        &workspace,
        &[
            "push",
            "--quiet",
            &upstream.to_string_lossy(),
            "HEAD:refs/heads/main",
        ],
    )?;
    let server_url = world.server_url();
    let cold = checkout_job(world, &head, &server_url)?;
    let scratch = Scratch::new()?;
    let ran = run_job(world, &cold, &scratch, false)?;
    ensure!(
        ran.code == Some(0) && ran.has_line("job succeeded"),
        "cold checkout\n{}\n{}",
        ran.stdout,
        ran.stderr
    );
    let digest = "a".repeat(64);
    populate_cas(world, &digest)?;
    world.install_mise()?;
    let bin = world.binary_dir().join("tool-bin");
    let mut entry = Entry::bin(&bin);
    entry.tool_versions = vec![("node".to_owned(), "26.13.1".to_owned())];
    write(world, &entry)?;
    install_guard(world)?;
    world.seal_store()?;
    let warm = combined_job(world, &head, &server_url, &digest)?;
    Ok((warm, head))
}

fn median(values: &mut [f64]) -> f64 {
    values.sort_by(f64::total_cmp);
    let middle = values.len() / 2;
    if values.len().is_multiple_of(2) {
        f64::midpoint(values[middle - 1], values[middle])
    } else {
        values[middle]
    }
}

#[test]
fn warm_combined_checkout_setup_velnor_and_mise_runs_from_caches() -> Result<()> {
    let world = World::new()?;
    let (warm, head) = prepare(&world)?;
    let scratch = Scratch::new()?;
    let ran = run_job(&world, &warm, &scratch, true)?;
    ensure!(
        ran.code == Some(0) && ran.has_line("job succeeded"),
        "{}\n{}",
        ran.stdout,
        ran.stderr
    );
    ensure!(
        ran.has_line(&format!(
            "velnor: velnor-ci {VERSION} ready in {}",
            world
                .store
                .join("tools/velnor-ci")
                .join("a".repeat(64))
                .display()
        )),
        "{}",
        ran.stdout
    );
    ensure!(
        ran.has_line(&format!(
            "velnor: tools {} ready (installed nothing)",
            world.activation_key()
        )),
        "{}",
        ran.stdout
    );
    ensure!(world.mise_calls().is_empty(), "{:?}", world.mise_calls());
    ensure!(
        !guard_log(&world).exists(),
        "a warm action spawned a child: {}",
        fs::read_to_string(guard_log(&world)).unwrap_or_default()
    );
    let checked_out = scratch.workspace();
    ensure!(
        git(&checked_out, &["rev-parse", "HEAD"])? == head,
        "the checkout did not reach the expected commit"
    );
    ensure!(
        checked_out.join("mise.toml").is_file(),
        "mise.toml is missing"
    );
    ensure!(
        checked_out.join("mise.lock").is_file(),
        "mise.lock is missing"
    );
    ensure!(
        git(&checked_out, &["status", "--porcelain"])?.is_empty(),
        "the warm checkout left a dirty workspace"
    );
    run_benchmark(&world, &warm)
}

fn benchmark_runs(
    world: &World,
    warm: &Path,
    runs: usize,
) -> Result<(Vec<f64>, usize, Vec<String>)> {
    let mut millis = Vec::with_capacity(runs);
    let mut errors = 0_usize;
    let mut details = Vec::new();
    for _ in 0..runs {
        let scratch = Scratch::new()?;
        let ran = run_job(world, warm, &scratch, true)?;
        let ok = ran.code == Some(0) && ran.has_line("job succeeded") && !guard_log(world).exists();
        if !ok {
            errors += 1;
            details.push(format!("{}\n{}", ran.stdout, ran.stderr));
        }
        millis.push(ran.elapsed.as_secs_f64() * 1000.0);
    }
    Ok((millis, errors, details))
}

fn run_benchmark(world: &World, warm: &Path) -> Result<()> {
    let raw_runs = std::env::var("VELNOR_WARM_BENCH_RUNS").unwrap_or_default();
    let runs: usize = if raw_runs.is_empty() {
        if cfg!(target_os = "linux") {
            7
        } else {
            return Ok(());
        }
    } else {
        raw_runs.parse().context("parse VELNOR_WARM_BENCH_RUNS")?
    };
    let (millis, errors, details) = benchmark_runs(world, warm, runs)?;
    let warm_median = median(&mut millis.clone());
    if let Ok(path) = std::env::var("VELNOR_WARM_BENCH_OUT") {
        let report = json!({
            "runs": runs,
            "millis": millis,
            "median_ms": warm_median,
            "errors": errors,
            "details": details,
        });
        fs::write(path, serde_json::to_vec_pretty(&report)?)?;
    }
    ensure!(
        errors == 0,
        "{errors} warm runs failed:\n{}",
        details.join("\n")
    );
    ensure!(
        warm_median < 250.0,
        "the warm combined median {warm_median:.1} ms is not below 250 ms: {millis:?}"
    );
    Ok(())
}
