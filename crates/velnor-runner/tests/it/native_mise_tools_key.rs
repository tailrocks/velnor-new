// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, ensure};

use crate::mise_double::prepared;
use crate::mise_world::{CONFIG, World, job_fixture};

const TOOLCHAIN: &[u8] = b"[toolchain]\nchannel = \"1.100.0\"\n";

struct Pinned {
    store: Keys,
    activation: Keys,
}

struct Keys {
    lock: &'static str,
    lock_and_toolchain: &'static str,
    no_lock: &'static str,
    empty_lock: &'static str,
    empty_toolchain: &'static str,
}

#[cfg(all(target_os = "linux", target_arch = "aarch64"))]
const PINNED: Pinned = Pinned {
    store: Keys {
        lock: "9fc5473e5ebfa67ba39121d622cceae68a5aca27455148350d621eb5273da04e",
        lock_and_toolchain: "df60266d3bd6a7849c9d50af513c08bc5e93f0bf46de1b7e3a7802366f8e044a",
        no_lock: "5a4a2641d8834543c4ab02b3de7b025da64b5c5f8251190b7abd540541897328",
        empty_lock: "b5bd5ec5e564164d5c08b80c7b8fa5a36ea0a64c0b62a8e093ca1098490d0a58",
        empty_toolchain: "2a4b60bb6e5fac0916b8b7b9ba893448f52313cb8dda785af0699ce4e1fb589e",
    },
    activation: Keys {
        lock: "9e473b16f93bfb1fce01eeddd32dbaf694bd471a531fa57b98412df99f7d8663",
        lock_and_toolchain: "ec7400607f90858d17577ad3edf22b8544de7c2172c811318b414f14023e5210",
        no_lock: "",
        empty_lock: "",
        empty_toolchain: "f4f91d769222750557938922c95788b9954773fe40fd3a2c6cb67c8eeeb7183a",
    },
};

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
const PINNED: Pinned = Pinned {
    store: Keys {
        lock: "3c22b00bf84e2706257f444a8aeaaaea5ab68792a2a9934ea34826a954e9779a",
        lock_and_toolchain: "8c68663f33c4d96c368a4796c174b41076757d7771cd838a934f701dd8d3cb40",
        no_lock: "4df8aa90260316e47e4507d23e712058e267d62e3dc8261f8048cda20c80ef8b",
        empty_lock: "1ca08f418bf06615b4e3a327e2595cbeabd030e688f8b6590e7e3bd75db817c2",
        empty_toolchain: "8baec7a9bc2007bec1b63e915493041db1ae64995abb2401fdbef9fc4566658b",
    },
    activation: Keys {
        lock: "97f911ede7864d6bcf5d4b6ef5ab396035568c49a7e15e5eb148d50d2c3f250a",
        lock_and_toolchain: "b196c07554bde5f82f9a7bec4530a492045815943f5bb708139ecf51264b707d",
        no_lock: "",
        empty_lock: "",
        empty_toolchain: "6e1601ee6fc12ef5a22a4446673d6809ee24a9faeb4f97028384ebaaf40e11db",
    },
};

#[cfg(all(target_os = "macos", target_arch = "aarch64"))]
const PINNED: Pinned = Pinned {
    store: Keys {
        lock: "1ad33403a2a3a389f5720d5d9e7681749dfdcd7af17eb25eacf1313f2b5b5c97",
        lock_and_toolchain: "141e75b3230295e008494e33baa7c16733e6e5da498925c06ce485694b744262",
        no_lock: "4d5cfd1a4db0fa350082cedfa088f69b1f44f1c527c4259daf939cc40c34a8f1",
        empty_lock: "a38e5b9aebda0115d374f0cde3bf3068e37e1e93e5488ab777c96349856edc07",
        empty_toolchain: "e6da34fb854d94f75cb77d24cc791d4570604c5c013b0a40967148504ac960c5",
    },
    activation: Keys {
        lock: "f0b2527d77eb80d86501eedaa23d5cf527c486473a0c6d0be5ab816efdd4c03c",
        lock_and_toolchain: "0c034561de05041737469f9073166e4fc53f8e88e86e15200674f7c6ff4215a7",
        no_lock: "",
        empty_lock: "",
        empty_toolchain: "21159c2da12cb1d526ea5ae0b52cbcbf51efdc71fe2961c4b6f9f6c4c5dd77eb",
    },
};

#[cfg(all(target_os = "macos", target_arch = "x86_64"))]
const PINNED: Pinned = Pinned {
    store: Keys {
        lock: "0483e78b0a2c4a5166654aba48335b2f1f1d18b108be397e197c77d05708861d",
        lock_and_toolchain: "b6cf21fe2d082debd53e14bfa1fa8241a948e006267cb32b64f6771dbbce2562",
        no_lock: "9da3b086f7f44273bd2c6f6dd23b706e6985ac437582d17ded556429c4093369",
        empty_lock: "635fa9224cf173d3b61a5a552c9023e138f82e4f17cc5e5a7538daec4950a14d",
        empty_toolchain: "5ee68f63993566c295202109e096ca133b409254976614d22ba8501de36b78c8",
    },
    activation: Keys {
        lock: "776d9b4763a0ec231ae3a1f271721de9d586481847d0772c441e0854bac9198a",
        lock_and_toolchain: "59b86afe6b021c287fc6838e23174e3d9725864aaf07aee2b66b6609add8c43f",
        no_lock: "",
        empty_lock: "",
        empty_toolchain: "519c014cd922f49f6cbc4399497c69c6f1e55d397847c787fdd71c5be51a6a4a",
    },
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
    assert_keyed(&world, PINNED.store.lock)
}

#[test]
fn mise_action_tools_key_includes_the_committed_rust_toolchain() -> Result<()> {
    let world = prepared()?;
    world.commit_rust_toolchain(TOOLCHAIN)?;
    assert_keyed(&world, PINNED.store.lock_and_toolchain)
}

#[test]
fn mise_action_tools_key_of_a_workspace_without_mise_lock_is_pinned() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(false)?;
    assert_keyed(&world, PINNED.store.no_lock)
}

#[test]
fn mise_action_tools_key_tells_a_missing_lock_from_an_empty_one() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.write_workspace(CONFIG.as_bytes(), b"", true)?;
    assert_keyed(&world, PINNED.store.empty_lock)
}

#[test]
fn mise_action_tools_key_tells_an_empty_rust_toolchain_from_a_missing_one() -> Result<()> {
    let world = prepared()?;
    world.commit_rust_toolchain(b"")?;
    assert_keyed(&world, PINNED.store.empty_toolchain)
}

#[test]
fn mise_action_install_mode_tools_key_is_pinned_to_its_formula() -> Result<()> {
    assert_ready(&prepared()?, PINNED.activation.lock)
}

#[test]
fn mise_action_install_mode_tools_key_includes_the_committed_rust_toolchain() -> Result<()> {
    let world = prepared()?;
    world.commit_rust_toolchain(TOOLCHAIN)?;
    assert_ready(&world, PINNED.activation.lock_and_toolchain)
}

#[test]
fn mise_action_install_mode_tools_key_tells_an_empty_rust_toolchain_from_a_missing_one()
-> Result<()> {
    let world = prepared()?;
    world.commit_rust_toolchain(b"")?;
    assert_ready(&world, PINNED.activation.empty_toolchain)
}
