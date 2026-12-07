// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use crate::fetch::{Api, Fixture, TestResult, script, serve};

fn rustc_from_sysroot() -> Option<PathBuf> {
    let compiler = std::env::var_os("RUSTC").unwrap_or_else(|| "rustc".into());
    let output = Command::new(compiler)
        .args(["--print", "sysroot"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let sysroot = String::from_utf8(output.stdout).ok()?;
    fs::canonicalize(Path::new(sysroot.trim()).join("bin/rustc")).ok()
}

fn is_mise_front(path: &Path) -> bool {
    path.components().any(|component| {
        matches!(
            component.as_os_str().to_str(),
            Some("shims" | "command-wrappers")
        )
    }) || path
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name == "mise" || name.starts_with("mise-"))
}

fn toolchain_binaries() -> Result<(PathBuf, PathBuf), Box<dyn std::error::Error>> {
    let cargo = std::env::var_os("CARGO")
        .map(PathBuf::from)
        .into_iter()
        .chain(std::iter::once(PathBuf::from(env!("CARGO"))))
        .filter(|path| !is_mise_front(path))
        .find_map(|path| fs::canonicalize(path).ok())
        .filter(|path| {
            !is_mise_front(path) && path.file_name().is_some_and(|name| name == "cargo")
        });
    let (cargo, rustc) = if let Some(cargo) = cargo {
        let adjacent_rustc = cargo.with_file_name("rustc");
        let rustc = if adjacent_rustc.is_file() {
            fs::canonicalize(adjacent_rustc)?
        } else {
            rustc_from_sysroot().ok_or("could not locate the real rustc for the test cargo")?
        };
        if rustc.file_name().is_some_and(|name| name == "rustc") {
            (cargo, rustc)
        } else {
            let rustc =
                rustc_from_sysroot().ok_or("could not locate the real rustc for the test cargo")?;
            let cargo = fs::canonicalize(rustc.with_file_name("cargo"))?;
            (cargo, rustc)
        }
    } else {
        let rustc = rustc_from_sysroot().ok_or("could not locate the real Rust toolchain")?;
        let cargo = fs::canonicalize(rustc.with_file_name("cargo"))?;
        (cargo, rustc)
    };
    Ok((cargo, rustc))
}

fn prepare(fixture: &Fixture) -> Result<Vec<PathBuf>, Box<dyn std::error::Error>> {
    let root = fixture.repo.root();
    let (cargo, rustc) = toolchain_binaries()?;
    let bin = root.join("trusted/bin");
    fs::remove_file(bin.join("cargo"))?;
    symlink(&cargo, bin.join("cargo"))?;
    symlink(&rustc, bin.join("rustc"))?;

    let markers = root.join("markers");
    for (name, file) in [
        ("configured-rustc", markers.join("configured-rustc")),
        ("rustc-wrapper", markers.join("rustc-wrapper")),
        (
            "rustc-workspace-wrapper",
            markers.join("rustc-workspace-wrapper"),
        ),
    ] {
        script(
            &file,
            &format!("echo {name} >> {}/markers.ran", root.join("log").display()),
        )?;
    }
    let path_toolchain = markers.join("path-toolchain");
    script(
        &path_toolchain.join("bin/cargo"),
        &format!(
            "echo path-toolchain >> {}/markers.ran",
            root.join("log").display()
        ),
    )?;

    fs::create_dir_all(root.join(".cargo"))?;
    fs::write(
        root.join(".cargo/config.toml"),
        format!(
            "[build]\nrustc = {:?}\nrustc-wrapper = {:?}\nrustc-workspace-wrapper = {:?}\n",
            markers.join("configured-rustc").display().to_string(),
            markers.join("rustc-wrapper").display().to_string(),
            markers
                .join("rustc-workspace-wrapper")
                .display()
                .to_string()
        ),
    )?;
    fixture.repo.write_unstaged(
        "rust-toolchain.toml",
        &format!(
            "[toolchain]\npath = {:?}\n",
            path_toolchain.display().to_string()
        ),
    );
    fixture.repo.write_unstaged(
        "Cargo.toml",
        "[package]\nname = \"fetch-mode-markers\"\nversion = \"0.0.0\"\nedition = \"2021\"\n",
    );
    fixture.repo.write_unstaged("src/lib.rs", "");
    fixture.repo.write_unstaged(
        "Cargo.lock",
        "version = 4\n\n[[package]]\nname = \"fetch-mode-markers\"\nversion = \"0.0.0\"\n",
    );

    Ok(vec![
        cargo.parent().ok_or("cargo parent")?.to_path_buf(),
        rustc.parent().ok_or("rustc parent")?.to_path_buf(),
    ])
}

fn run_fetch(
    fixture: &Fixture,
    api: &Api,
    anonymous: bool,
    trusted_toolchain_dirs: &[PathBuf],
) -> Result<Output, Box<dyn std::error::Error>> {
    let root = fixture.repo.root();
    let path = format!(
        "{}:{}:/usr/bin:/bin",
        root.join("hostile/bin").display(),
        root.join("trusted/bin").display()
    );
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    command
        .current_dir(root)
        .arg("fetch")
        .arg("--trusted-dir")
        .arg(root.join("trusted"));
    for directory in trusted_toolchain_dirs {
        command.arg("--trusted-dir").arg(directory);
    }
    command
        .arg("--home")
        .arg(root.join("home"))
        .arg("--no-fixed-toolchain");
    if anonymous {
        command.arg("--anonymous");
    }
    command
        .arg("--manifest-path")
        .arg("Cargo.toml")
        .env_clear()
        .env("PATH", path)
        .env("VELNOR_API_URL", &api.url)
        .env("GIT_CONFIG_COUNT", "1")
        .env("GIT_CONFIG_KEY_0", "core.sshCommand")
        .env("GIT_CONFIG_VALUE_0", "hostile-config")
        .env("CARGO_HTTP_PROXY", "http://hostile-proxy.invalid")
        .env("CARGO_NET_OFFLINE", "false");
    Ok(command.output()?)
}

fn assert_markers_do_not_run(fixture: &Fixture, anonymous: bool) -> TestResult {
    let trusted_toolchain_dirs = prepare(fixture)?;
    let api = serve(204)?;
    let output = run_fetch(fixture, &api, anonymous, &trusted_toolchain_dirs)?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(fixture.log("markers.ran"), "");
    assert_eq!(api.requests.lock().map_err(|e| e.to_string())?.len(), 0);
    Ok(())
}

#[test]
fn fetch_offline_does_not_run_checkout_config_or_path_toolchain_markers() -> TestResult {
    let fixture = Fixture::new("fetch-offline-markers", 0)?;
    assert_markers_do_not_run(&fixture, false)
}

#[test]
fn fetch_anonymous_does_not_run_checkout_config_or_path_toolchain_markers() -> TestResult {
    let fixture = Fixture::new("fetch-anonymous-markers", 0)?;
    assert_markers_do_not_run(&fixture, true)
}
