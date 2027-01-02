// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::env;
use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::hardening::{non_cargo_system_dirs, prepend_path, write_mise_pin};
use super::{Checkout, TestResult};
use crate::check_metadata_mise::{
    MiseShimEnv, mise_binary, own_channel, symlink_cargo, write_env_recorder, write_trap_script,
};

const MIRROR_MARKER: &str = "# velnor-ci crates-mirror owns this file\n";

fn check_mirror_and_mbx_wrappers(channel: &str) -> TestResult {
    for (name, use_cargo_home) in [("wrap-ch", true), ("wrap-mch", false)] {
        let env = MiseShimEnv::new(name, channel, use_cargo_home)?;
        let checkout = Checkout::new(name)?;
        write_mise_pin(&checkout, channel)?;

        let mirror_dir = env.base().join("mirror-wrap");
        let mirror_trap = env.base().join("mirror.ran");
        write_trap_script(&mirror_dir.join("cargo"), &mirror_trap)?;
        fs::write(mirror_dir.join("config.toml"), MIRROR_MARKER)?;

        let mode_dir = env.base().join("mirror-mode-wrap");
        let mode_trap = env.base().join("mirror-mode.ran");
        write_trap_script(&mode_dir.join("cargo"), &mode_trap)?;
        fs::write(
            mode_dir.join("velnor-cargo-mode"),
            "mirror=off\nmbx=required\n",
        )?;

        let mbx_dir = env.base().join("mbx-wrap");
        let mbx_trap = env.base().join("mbx.ran");
        write_trap_script(&mbx_dir.join("cargo"), &mbx_trap)?;
        fs::write(mbx_dir.join("mbx-target"), "")?;

        let mbx_ver = env.base().join("mbx-bin/mbx-2.0.1");
        let mbx_sym_dir = env.base().join("mbx-sym");
        let mbx_sym_trap = env.base().join("mbx-sym.ran");
        write_trap_script(&mbx_ver, &mbx_sym_trap)?;
        symlink_cargo(&mbx_sym_dir, &mbx_ver)?;

        let wrapped_path = prepend_path(&[mirror_dir, mode_dir, mbx_dir, mbx_sym_dir], env.path())?;
        for mbx_required in [false, true] {
            let mut cmd = env.command(checkout.path());
            cmd.env("PATH", &wrapped_path);
            if mbx_required {
                cmd.env("VELNOR_CARGO_MBX", "required");
            }
            let out = cmd.output()?;
            assert!(
                out.status.success(),
                "{name}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        if !use_cargo_home {
            let fb = env
                .command(checkout.path())
                .env("PATH", &wrapped_path)
                .env_remove("MISE_CARGO_HOME")
                .output()?;
            assert!(
                !fb.status.success(),
                "fallback trap check unexpectedly passed"
            );
        }
        assert!(!mirror_trap.exists(), "{name}: crates-mirror trap ran");
        assert!(!mode_trap.exists(), "{name}: mirror-mode trap ran");
        assert!(!mbx_trap.exists(), "{name}: mbx-target trap ran");
        assert!(!mbx_sym_trap.exists(), "{name}: mbx-2.0.1 symlink trap ran");
    }
    velnor_test_support::assert_no_temporary_mise_links();
    Ok(())
}

fn check_mise_front_copy(channel: &str) -> TestResult {
    let env = MiseShimEnv::new("mise-copy", channel, true)?;
    let checkout = Checkout::new("mise-copy")?;
    write_mise_pin(&checkout, channel)?;
    fs::remove_dir_all(env.base().join("mise-data"))?;

    let alt_bin = env.base().join("alt-bin");
    fs::create_dir_all(&alt_bin)?;
    let copied_mise = alt_bin.join("mise-2026.11.10");
    fs::copy(mise_binary()?, &copied_mise)?;
    symlink_cargo(&alt_bin, &copied_mise)?;
    let direct_path = prepend_path(std::slice::from_ref(&alt_bin), env.path())?;
    let direct_out = env
        .command(checkout.path())
        .env("PATH", direct_path)
        .output()?;
    assert!(
        direct_out.status.success(),
        "mise-2026.11.10 copy was not skipped: {}",
        String::from_utf8_lossy(&direct_out.stderr)
    );

    let os_dirs = non_cargo_system_dirs(env.path());
    let alt_path = env::join_paths(std::iter::once(alt_bin).chain(os_dirs))?;
    let fb_out = env
        .command(checkout.path())
        .env("PATH", alt_path)
        .env("CARGO_HOME", env.base().join("empty-cargo-home"))
        .env_remove("MISE_CARGO_HOME")
        .output()?;
    let stderr = String::from_utf8_lossy(&fb_out.stderr);
    assert!(
        !fb_out.status.success() && stderr.contains("mise"),
        "unexpected fallback output: {stderr}"
    );
    velnor_test_support::assert_no_temporary_mise_links();
    Ok(())
}

fn configure_home_var(cmd: &mut Command, key: &str, value: Option<&Path>) {
    match value {
        None => {
            cmd.env_remove(key);
        }
        Some(path) => {
            cmd.env(key, path);
        }
    }
}

fn check_mise_homes(channel: &str) -> TestResult {
    let env = MiseShimEnv::new("mise-homes", channel, false)?;
    let checkout = Checkout::new("mise-homes")?;
    write_mise_pin(&checkout, channel)?;

    let mise_rustup = env.base().join("alt-mise-rustup");
    fs::create_dir_all(&mise_rustup)?;
    symlink(
        env.base().join("rustup-home/toolchains"),
        mise_rustup.join("toolchains"),
    )?;
    let empty_dir = env.base().join("no-toolchains");
    fs::create_dir_all(&empty_dir)?;
    let empty_val = PathBuf::from("");
    for rustup_ov in [None, Some(empty_val.as_path()), Some(empty_dir.as_path())] {
        for cargo_ov in [None, Some(empty_val.as_path())] {
            let mut cmd = env.command(checkout.path());
            cmd.env("MISE_RUSTUP_HOME", &mise_rustup);
            configure_home_var(&mut cmd, "RUSTUP_HOME", rustup_ov);
            configure_home_var(&mut cmd, "CARGO_HOME", cargo_ov);
            let out = cmd.output()?;
            assert!(
                out.status.success(),
                "MISE_RUSTUP_HOME failed: {}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    let rec_dir = env.base().join("home-rec");
    let rec_mise = rec_dir.join("mise-2026.11.10");
    let env_log = env.base().join("home-rec.env");
    write_env_recorder(&rec_mise, &env_log)?;
    symlink_cargo(&rec_dir, &rec_mise)?;
    let rec_path =
        env::join_paths(std::iter::once(rec_dir).chain(non_cargo_system_dirs(env.path())))?;
    let expected_rustup = format!("RUSTUP_HOME={}", mise_rustup.display());
    for rustup_ov in [None, Some(empty_val.as_path()), Some(empty_dir.as_path())] {
        let _ = fs::remove_file(&env_log);
        let mut cmd = env.command(checkout.path());
        cmd.env("PATH", &rec_path)
            .env("MISE_RUSTUP_HOME", &mise_rustup)
            .env_remove("CARGO_HOME")
            .env_remove("MISE_CARGO_HOME");
        configure_home_var(&mut cmd, "RUSTUP_HOME", rustup_ov);
        let _ = cmd.output()?;
        let logged = fs::read_to_string(&env_log)?;
        assert!(
            logged.lines().any(|l| l == expected_rustup),
            "missing {expected_rustup} in:\n{logged}"
        );
    }

    let prec_out = env
        .command(checkout.path())
        .env("RUSTUP_HOME", env.base().join("rustup-home"))
        .env("MISE_RUSTUP_HOME", &empty_dir)
        .output()?;
    assert!(
        prec_out.status.success(),
        "valid RUSTUP_HOME overridden: {}",
        String::from_utf8_lossy(&prec_out.stderr)
    );
    velnor_test_support::assert_no_temporary_mise_links();
    Ok(())
}

#[test]
fn check_metadata_skips_wrappers_and_supports_mise_front_and_mise_homes() -> TestResult {
    let channel = own_channel()?;
    check_mirror_and_mbx_wrappers(&channel)?;
    check_mise_front_copy(&channel)?;
    check_mise_homes(&channel)?;
    Ok(())
}
