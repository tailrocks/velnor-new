// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, ensure};

use crate::mise_double::prepared;
use crate::mise_world::{CONFIG, World, job_fixture};

const TOOLCHAIN: &[u8] = b"[toolchain]\nchannel = \"1.100.0\"\n";

struct Keys {
    lock: &'static str,
    lock_and_toolchain: &'static str,
    no_lock: &'static str,
    empty_lock: &'static str,
    empty_toolchain: &'static str,
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const PINNED: Keys = Keys {
    lock: "b963fdd4e9bca8c3",
    lock_and_toolchain: "5ec01051a4bc61ea",
    no_lock: "443a16cd17288b4d",
    empty_lock: "5956c771cf7c15a3",
    empty_toolchain: "57f268cfc802a824",
};

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PINNED: Keys = Keys {
    lock: "4f860a54954accb8",
    lock_and_toolchain: "011b16a81e561bdd",
    no_lock: "a11b0f783aabaffa",
    empty_lock: "a77b8763e9add226",
    empty_toolchain: "52bd2fb2fa58fa71",
};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const PINNED: Keys = Keys {
    lock: "6046ad48e539ec4c",
    lock_and_toolchain: "6fd01f194b59467e",
    no_lock: "268e5b50078bcd8a",
    empty_lock: "4890daac0e675df2",
    empty_toolchain: "d6d940b6b8528812",
};

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const PINNED: Keys = Keys {
    lock: "8fcdfd61bd7479fd",
    lock_and_toolchain: "0af8ff597848afc0",
    no_lock: "f1e61d16277b0a65",
    empty_lock: "3956cc69a9f6a3d7",
    empty_toolchain: "1fe7acdbf52f88c0",
};

#[cfg(not(any(
    all(target_os = "linux", target_arch = "aarch64"),
    all(target_os = "linux", target_arch = "x86_64"),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "macos", target_arch = "x86_64"),
)))]
compile_error!("native_mise_tools_key has no pinned keys for this target; add its row to PINNED");

fn assert_keyed(world: &World, key: &str) -> Result<()> {
    let mut job = job_fixture("mise_action_ok");
    for name in ["install", "env", "export_path", "add_shims_to_path"] {
        job = world.with_input(&job, name, "false")?;
    }
    job = world.with_input(&job, "working_directory", &world.temp().to_string_lossy())?;
    let job = world.with_final_script(&job, "echo \"data=$MISE_DATA_DIR\"")?;
    let ran = world.run(&job, &[])?;
    let data = ran
        .stdout
        .lines()
        .find_map(|line| line.strip_prefix("data="))
        .unwrap_or_default();
    ensure!(
        data.ends_with(&format!("/tools/{key}/data")),
        "expected tools/{key}/data, got {data}\n{}",
        ran.stdout
    );
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(world.mise_calls().is_empty(), "{:?}", world.mise_calls());
    Ok(())
}

fn assert_ready(world: &World, key: &str) -> Result<()> {
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    let ready = format!("velnor: tools {key} ready (installed nothing)");
    ensure!(ran.has_line(&ready), "{ready}\n{}", ran.stdout);
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_tools_key_is_pinned_to_its_formula() -> Result<()> {
    let world = prepared()?;
    assert_keyed(&world, PINNED.lock)
}

#[test]
fn mise_action_tools_key_includes_the_committed_rust_toolchain() -> Result<()> {
    let world = prepared()?;
    world.commit_rust_toolchain(TOOLCHAIN)?;
    assert_keyed(&world, PINNED.lock_and_toolchain)
}

#[test]
fn mise_action_tools_key_of_a_workspace_without_mise_lock_is_pinned() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(false)?;
    assert_keyed(&world, PINNED.no_lock)
}

#[test]
fn mise_action_tools_key_tells_a_missing_lock_from_an_empty_one() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.write_workspace(CONFIG.as_bytes(), b"", true)?;
    assert_keyed(&world, PINNED.empty_lock)
}

#[test]
fn mise_action_tools_key_tells_an_empty_rust_toolchain_from_a_missing_one() -> Result<()> {
    let world = prepared()?;
    world.commit_rust_toolchain(b"")?;
    assert_keyed(&world, PINNED.empty_toolchain)
}

#[test]
fn mise_action_install_mode_tools_key_is_pinned_to_its_formula() -> Result<()> {
    assert_ready(&prepared()?, PINNED.lock)
}

#[test]
fn mise_action_install_mode_tools_key_includes_the_committed_rust_toolchain() -> Result<()> {
    let world = prepared()?;
    world.commit_rust_toolchain(TOOLCHAIN)?;
    assert_ready(&world, PINNED.lock_and_toolchain)
}

#[test]
fn mise_action_install_mode_tools_key_tells_an_empty_rust_toolchain_from_a_missing_one()
-> Result<()> {
    let world = prepared()?;
    world.commit_rust_toolchain(b"")?;
    assert_ready(&world, PINNED.empty_toolchain)
}
