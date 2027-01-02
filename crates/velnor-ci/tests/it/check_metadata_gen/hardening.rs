// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::error::Error;
use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use super::{Checkout, TestResult};
use crate::check_metadata_mise::{
    MiseShimEnv, own_channel, symlink_cargo, write_env_recorder, write_trap_script,
};

pub(super) fn write_mise_pin(checkout: &Checkout, pin: &str) -> TestResult {
    checkout.write("mise.toml", &format!("[tools]\nrust = \"{pin}\"\n"))?;
    checkout.git(&["add", "."])
}

pub(super) fn non_cargo_system_dirs(path: &std::ffi::OsStr) -> Vec<PathBuf> {
    env::split_paths(path)
        .filter(|dir| !dir.join("cargo").exists())
        .collect()
}

pub(super) fn prepend_path(
    prefix: &[PathBuf],
    base_path: &std::ffi::OsStr,
) -> Result<OsString, Box<dyn Error>> {
    let mut dirs = prefix.to_vec();
    dirs.extend(env::split_paths(base_path));
    Ok(env::join_paths(dirs)?)
}

fn assert_recorded_env(checkout: &Checkout, env: &MiseShimEnv, channel: &str) -> TestResult {
    let rec_dir = env.base().join("recorder-bin");
    let rec_mise = rec_dir.join("mise-2026.11.10");
    let env_log = env.base().join("recorded.env");
    write_env_recorder(&rec_mise, &env_log)?;
    symlink_cargo(&rec_dir, &rec_mise)?;
    write_mise_pin(checkout, channel)?;
    let path = env::join_paths(
        [rec_dir, PathBuf::from("rel-seg"), PathBuf::from(".")]
            .into_iter()
            .chain(non_cargo_system_dirs(env.path())),
    )?;
    let output = env
        .command(checkout.path())
        .env("PATH", path)
        .env_remove("MISE_CARGO_HOME")
        .output()?;
    assert!(!output.status.success(), "env recorder unexpectedly passed");
    let logged = fs::read_to_string(&env_log)?;
    for expected in [
        "MISE_NO_CONFIG=1",
        "MISE_NO_ENV=1",
        "MISE_NO_HOOKS=1",
        "MISE_AUTO_INSTALL=false",
        "MISE_EXEC_AUTO_INSTALL=false",
        "RUSTUP_AUTO_INSTALL=0",
        &format!("MISE_RUST_VERSION={channel}"),
        &format!("RUSTUP_TOOLCHAIN={channel}"),
    ] {
        assert!(
            logged.lines().any(|line| line == expected),
            "missing {expected} in:\n{logged}"
        );
    }
    let child_path = logged
        .lines()
        .find_map(|line| line.strip_prefix("PATH="))
        .ok_or("missing PATH in child env")?;
    assert!(
        env::split_paths(child_path).all(|dir| dir.is_absolute()),
        "relative PATH leaked: {child_path}"
    );
    Ok(())
}

fn assert_bad_pins_rejected(checkout: &Checkout, env: &MiseShimEnv) -> TestResult {
    let rec_dir = env.base().join("bad-pin-rec");
    let rec_mise = rec_dir.join("mise-2026.11.10");
    let env_log = env.base().join("bad-pin.env");
    write_env_recorder(&rec_mise, &env_log)?;
    symlink_cargo(&rec_dir, &rec_mise)?;
    let path = env::join_paths(std::iter::once(rec_dir).chain(non_cargo_system_dirs(env.path())))?;
    for bad in [
        "",
        "--bad",
        "/tmp/evil",
        ".",
        "..",
        "a..b",
        "_foo",
        "system",
        "latest",
    ] {
        write_mise_pin(checkout, bad)?;
        let _ = fs::remove_file(&env_log);
        let _ = env
            .command(checkout.path())
            .env("PATH", &path)
            .env_remove("MISE_CARGO_HOME")
            .output()?;
        let logged = fs::read_to_string(&env_log)?;
        assert!(
            !logged
                .lines()
                .any(|line| line.starts_with("MISE_RUST_VERSION=")),
            "bad pin {bad:?} leaked MISE_RUST_VERSION:\n{logged}"
        );
        assert!(
            !logged
                .lines()
                .any(|line| line.starts_with("RUSTUP_TOOLCHAIN=")),
            "bad pin {bad:?} leaked RUSTUP_TOOLCHAIN:\n{logged}"
        );
    }
    Ok(())
}

#[test]
fn check_metadata_under_mise_shim_supports_toolchain_channel_and_fails_on_drift_or_bad_pin()
-> TestResult {
    let channel = own_channel()?;
    let rec_env = MiseShimEnv::new("rec-shim", &channel, false)?;
    let rec_checkout = Checkout::new("rec-checkout")?;
    assert_recorded_env(&rec_checkout, &rec_env, &channel)?;
    assert_bad_pins_rejected(&rec_checkout, &rec_env)?;

    for (name, use_cargo_home) in [("tc-cargo-home", true), ("tc-mise-cargo-home", false)] {
        let env = MiseShimEnv::new(name, &channel, use_cargo_home)?;
        let checkout = Checkout::new(name)?;
        checkout.write(
            "rust-toolchain.toml",
            &format!("[toolchain]\nchannel = \"{channel}\"\n"),
        )?;
        checkout.git(&["add", "."])?;
        let pass_out = env.run_check_metadata(checkout.path())?;
        assert!(
            pass_out.status.success(),
            "{name} toolchain channel failed: {}",
            String::from_utf8_lossy(&pass_out.stderr)
        );
        write_mise_pin(&checkout, "99.99.99")?;
        assert!(
            !env.run_check_metadata(checkout.path())?.status.success(),
            "{name}: 99.99.99 unexpectedly passed"
        );
        if !use_cargo_home {
            let mut shim_uninst = env.command(checkout.path());
            shim_uninst.env_remove("MISE_CARGO_HOME");
            assert!(
                !shim_uninst.output()?.status.success(),
                "shim-fallback: 99.99.99 unexpectedly passed"
            );
        }
        write_mise_pin(&checkout, &channel)?;
        checkout.write("src/main.rs", "fn main() {}\n")?;
        checkout.git(&["add", "."])?;
        assert!(
            !env.run_check_metadata(checkout.path())?.status.success(),
            "{name}: drift passed"
        );
    }
    velnor_test_support::assert_no_temporary_mise_links();
    Ok(())
}

#[test]
fn check_metadata_ignores_non_absolute_path_and_home_entries() -> TestResult {
    let channel = own_channel()?;
    let env = MiseShimEnv::new("non-abs", &channel, false)?;
    let checkout = Checkout::new("non-abs")?;
    write_mise_pin(&checkout, &channel)?;

    let trap_path = env.base().join("trap-path-cargo");
    let trap_cargo_home = env.base().join("trap-cargo-home");
    let trap_home_cargo = env.base().join("trap-home-cargo");
    write_trap_script(&checkout.path().join("cargo"), &trap_path)?;
    write_trap_script(&checkout.path().join("bin/cargo"), &trap_cargo_home)?;
    write_trap_script(&checkout.path().join(".cargo/bin/cargo"), &trap_home_cargo)?;
    let os_dirs = non_cargo_system_dirs(env.path());
    let shim_only_path = prepend_path(
        &[env.base().join("mise-shims")],
        &env::join_paths(&os_dirs)?,
    )?;

    let mut path_rel = OsString::from(".:");
    path_rel.push(&shim_only_path);
    let mut path_empty_head = OsString::from(":");
    path_empty_head.push(&shim_only_path);
    let mut path_empty_tail = shim_only_path.clone();
    path_empty_tail.push(":");

    for (label, path_val, rel_cargo_home) in [
        ("path-dot", path_rel, false),
        ("path-empty-head", path_empty_head, false),
        ("path-empty-tail", path_empty_tail, false),
        ("cargo-home-dot", shim_only_path.clone(), true),
    ] {
        let mut cmd = env.command(checkout.path());
        cmd.env("PATH", path_val);
        if rel_cargo_home {
            cmd.env("CARGO_HOME", ".");
        }
        let out = cmd.output()?;
        assert!(
            out.status.success(),
            "{label}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let mut home_cmd = env.command(checkout.path());
    home_cmd
        .env("PATH", shim_only_path)
        .env_remove("CARGO_HOME")
        .env_remove("MISE_CARGO_HOME")
        .env("HOME", ".");
    let _ = home_cmd.output()?;

    let rec_dir = env.base().join("rel-rec");
    let rec_mise = rec_dir.join("mise-2026.11.10");
    let env_log = env.base().join("rel-rec.env");
    write_env_recorder(&rec_mise, &env_log)?;
    symlink_cargo(&rec_dir, &rec_mise)?;
    let _ = env
        .command(checkout.path())
        .env(
            "PATH",
            prepend_path(&[rec_dir], &env::join_paths(&os_dirs)?)?,
        )
        .env("HOME", ".")
        .env("CARGO_HOME", ".")
        .env("MISE_CARGO_HOME", ".")
        .env("RUSTUP_HOME", ".")
        .output()?;
    let logged = fs::read_to_string(&env_log)?;
    for scrubbed in [
        "HOME=.",
        "CARGO_HOME=.",
        "MISE_CARGO_HOME=.",
        "RUSTUP_HOME=.",
    ] {
        assert!(
            !logged.lines().any(|l| l == scrubbed),
            "relative {scrubbed} leaked"
        );
    }

    write_mise_pin(&checkout, "99.99.99")?;
    let mut neg = env.command(checkout.path());
    neg.env("PATH", prepend_path(&[PathBuf::from(".")], env.path())?)
        .env("CARGO_HOME", ".")
        .env("HOME", ".");
    assert!(
        !neg.output()?.status.success(),
        "99.99.99 unexpectedly passed"
    );
    assert!(!trap_path.exists(), "PATH relative trap executed");
    assert!(
        !trap_cargo_home.exists(),
        "CARGO_HOME relative trap executed"
    );
    assert!(!trap_home_cargo.exists(), "HOME relative trap executed");
    velnor_test_support::assert_no_temporary_mise_links();
    Ok(())
}
