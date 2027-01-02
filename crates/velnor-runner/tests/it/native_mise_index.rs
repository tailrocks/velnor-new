// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Result, ensure};

use crate::mise_double::prepared;
use crate::mise_index::{Entry, INDEX, READY, tamper, write, write_keys};
use crate::mise_store::{Ancestor, StoreMode};
use crate::mise_world::{World, assert_failed, job_fixture};

const LOCK: &str = "lockfile_version = 3\n\n[[tools.node]]\nversion = \"26.13.1\"\nbackend = \"core:node\"\n\n[[tools.python]]\nversion = \"3.12.0\"\nbackend = \"core:python\"\n";
const PROBE: &str = "echo \"data=$MISE_DATA_DIR\"; echo \"tool=${VELNOR_TOOL_NODE-unset}\"; echo \"rustup=${RUSTUP_TOOLCHAIN-unset}\"; echo \"hd=$MISE_NO_CONFIG/$MISE_NO_ENV/$MISE_NO_HOOKS\"; echo \"auto=$MISE_AUTO_INSTALL\"; echo \"path=$PATH\"";
const KEYS_A: &str =
    "[settings]\nlockfile = true\n\n[tools]\nnode = \"26.13.1\"\npython = \"3.12.0\"\n";
const KEYS_B: &str =
    "[settings]\nlockfile = true\n\n[tools]\npython = \"3.12.0\"\nnode = \"26.13.1\"\n";
const ARRAY_A: &str = "[settings]\nlockfile = true\n\n[tools]\nnode = [\"22.0.0\", \"26.13.1\"]\n";
const ARRAY_B: &str = "[settings]\nlockfile = true\n\n[tools]\nnode = [\"26.13.1\", \"22.0.0\"]\n";

fn probe_job(world: &World) -> Result<std::path::PathBuf> {
    world.with_final_script(&job_fixture("mise_action_ok"), PROBE)
}

fn field(ran: &crate::exec_support::Ran, name: &str) -> String {
    ran.stdout
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{name}=")))
        .unwrap_or_default()
        .to_owned()
}

#[test]
fn a_warm_tools_index_activates_without_running_mise() -> Result<()> {
    let world = prepared()?;
    let bin = world.binary_dir().join("tool-bin");
    let mut entry = Entry::bin(&bin);
    entry.env_exports = vec![("RUSTUP_TOOLCHAIN".to_owned(), "stable".to_owned())];
    entry.tool_versions = vec![("node".to_owned(), "26.13.1".to_owned())];
    write(&world, &entry)?;
    let job = probe_job(&world)?;
    let ran = world.run(&job, &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        ran.has_line(&format!(
            "velnor: tools {} ready (installed nothing)",
            world.activation_key()
        )),
        "{}",
        ran.stdout
    );
    ensure!(
        field(&ran, "data") == world.data_dir().to_string_lossy(),
        "{}",
        ran.stdout
    );
    ensure!(field(&ran, "tool") == "26.13.1", "{}", ran.stdout);
    ensure!(field(&ran, "rustup") == "stable", "{}", ran.stdout);
    ensure!(field(&ran, "hd") == "1/1/1", "{}", ran.stdout);
    ensure!(field(&ran, "auto") == "false", "{}", ran.stdout);
    ensure!(
        field(&ran, "path").contains(&bin.to_string_lossy().into_owned()),
        "{}",
        ran.stdout
    );
    ensure!(world.mise_calls().is_empty(), "{:?}", world.mise_calls());
    Ok(())
}

#[test]
fn a_tampered_tools_index_falls_back_to_the_slow_path() -> Result<()> {
    for corrupt in ["bytes", "marker"] {
        let world = prepared()?;
        let bin = world.binary_dir().join("tool-bin");
        let mut entry = Entry::bin(&bin);
        entry.tool_versions = vec![("node".to_owned(), "22.0.0".to_owned())];
        let (directory, _) = write(&world, &entry)?;
        if corrupt == "bytes" {
            tamper(&directory.join(INDEX))?;
        } else {
            std::fs::write(directory.join(READY), "not-the-digest\n")?;
        }
        let job = probe_job(&world)?;
        let ran = world.run(&job, &[])?;
        ensure!(ran.has_line("job succeeded"), "{corrupt}\n{}", ran.stdout);
        ensure!(
            ran.has_line(&format!(
                "velnor: tools {} ready (installed nothing)",
                world.activation_key()
            )),
            "{corrupt}\n{}",
            ran.stdout
        );
        ensure!(field(&ran, "tool") == "unset", "{corrupt}\n{}", ran.stdout);
        ensure!(
            !world.mise_calls().is_empty(),
            "{corrupt}: {:?}",
            world.mise_calls()
        );
    }
    Ok(())
}

#[test]
fn a_tools_index_naming_a_path_outside_the_store_is_refused() -> Result<()> {
    let world = prepared()?;
    let entry = Entry {
        bin_dirs: vec!["/tmp".to_owned()],
        env_exports: Vec::new(),
        tool_versions: Vec::new(),
        mbx: None,
    };
    write(&world, &entry)?;
    let job = probe_job(&world)?;
    let ran = world.run(&job, &[])?;
    assert_failed(
        &ran,
        "mise policy: PATH entry /tmp is outside the read-only tools store",
    );
    ensure!(world.mise_calls().is_empty(), "{:?}", world.mise_calls());
    Ok(())
}

fn rekey(world: &World, first: &str, second: &str, stale: &str, fresh: &str) -> Result<()> {
    world.install_mise()?;
    world.write_workspace(first.as_bytes(), LOCK.as_bytes(), true)?;
    let bin = world.binary_dir().join("tool-bin");
    let mut entry = Entry::bin(&bin);
    entry.tool_versions = vec![("node".to_owned(), stale.to_owned())];
    write(world, &entry)?;
    let key_a = world.activation_key();
    let job = probe_job(world)?;
    let ran = world.run(&job, &[])?;
    ensure!(
        ran.has_line(&format!("velnor: tools {key_a} ready (installed nothing)")),
        "{}",
        ran.stdout
    );
    ensure!(field(&ran, "tool") == stale, "{}", ran.stdout);
    ensure!(world.mise_calls().is_empty(), "{:?}", world.mise_calls());
    let first_data = field(&ran, "data");
    ensure!(!first_data.is_empty(), "{}", ran.stdout);
    world.write_workspace(second.as_bytes(), LOCK.as_bytes(), true)?;
    let key_b = world.activation_key();
    ensure!(key_a != key_b, "the reordered config kept key {key_a}");
    let ran = world.run(&job, &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        ran.has_line(&format!("velnor: tools {key_b} ready (installed nothing)")),
        "{}",
        ran.stdout
    );
    ensure!(
        field(&ran, "data") == first_data,
        "the shared ToolsStoreKey moved with the reordered config: {}",
        ran.stdout
    );
    ensure!(field(&ran, "tool") == "unset", "{}", ran.stdout);
    ensure!(
        !world.mise_calls().is_empty(),
        "the stale activation index was replayed"
    );
    let mut entry = Entry::bin(&bin);
    entry.tool_versions = vec![("node".to_owned(), fresh.to_owned())];
    write(world, &entry)?;
    let calls = world.mise_calls().len();
    let ran = world.run(&job, &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(field(&ran, "tool") == fresh, "{}", ran.stdout);
    ensure!(
        world.mise_calls().len() == calls,
        "the fresh activation index ran mise: {:?}",
        world.mise_calls()
    );
    Ok(())
}

#[test]
fn reordering_tools_keys_rekeys_the_activation_index() -> Result<()> {
    let world = World::new()?;
    rekey(&world, KEYS_A, KEYS_B, "22.0.0", "20.0.0")
}

#[test]
fn reordering_version_arrays_rekeys_the_activation_index() -> Result<()> {
    let world = World::new()?;
    rekey(&world, ARRAY_A, ARRAY_B, "22.0.0", "20.0.0")
}

#[test]
fn slow_activation_publishes_the_index_used_by_a_warm_run() -> Result<()> {
    let mut world = World::new()?;
    world.store_mode = StoreMode::Loose(Ancestor::Tools, 0o755);
    world.install_mise()?;
    world.init_workspace(true)?;
    let extra = world.binary_dir().join("zz-extra");
    std::fs::create_dir_all(&extra)?;
    world.configure_double(&[
        ("EXTRA_DIR", &extra.to_string_lossy()),
        ("EXTRA_ENV_NAME", "RUSTUP_TOOLCHAIN"),
        ("EXTRA_ENV_VALUE", "stable"),
        ("LS_JSON", r#"{"node":[{"version":"26.13.1"}]}"#),
    ])?;
    let job = probe_job(&world)?;
    let ran = world.run(&job, &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(!world.mise_calls().is_empty(), "mise never ran");
    ensure!(field(&ran, "tool") == "26.13.1", "{}", ran.stdout);
    ensure!(field(&ran, "rustup") == "stable", "{}", ran.stdout);
    let directory = world.index_dir();
    ensure!(
        directory.join(INDEX).is_file() && directory.join(READY).is_file(),
        "the index was not published at {}",
        directory.display()
    );
    let calls = world.mise_calls().len();
    world.store_mode = StoreMode::Sealed;
    let ran = world.run(&job, &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        ran.has_line(&format!(
            "velnor: tools {} ready (installed nothing)",
            world.activation_key()
        )),
        "{}",
        ran.stdout
    );
    ensure!(
        world.mise_calls().len() == calls,
        "the warm run ran mise: {:?}",
        world.mise_calls()
    );
    ensure!(field(&ran, "tool") == "26.13.1", "{}", ran.stdout);
    ensure!(field(&ran, "rustup") == "stable", "{}", ran.stdout);
    ensure!(
        field(&ran, "data") == world.data_dir().to_string_lossy(),
        "{}",
        ran.stdout
    );
    let path = field(&ran, "path");
    let bin = world.binary_dir().join("tool-bin");
    let bin_text = bin.to_string_lossy().into_owned();
    let extra_text = extra.to_string_lossy().into_owned();
    ensure!(
        path.contains(&bin_text) && path.contains(&extra_text),
        "{}",
        ran.stdout
    );
    ensure!(
        path.find(&bin_text) < path.find(&extra_text),
        "the tool bin precedence changed: {path}"
    );
    Ok(())
}

#[test]
fn a_valid_index_signed_for_another_key_is_not_replayed() -> Result<()> {
    for wrong in ["activation", "store"] {
        let world = prepared()?;
        let bin = world.binary_dir().join("tool-bin");
        let mut entry = Entry::bin(&bin);
        entry.tool_versions = vec![("node".to_owned(), "99.0.0".to_owned())];
        let store_key = if wrong == "store" {
            "0".repeat(64)
        } else {
            world.tools_key()
        };
        let activation = if wrong == "activation" {
            "0".repeat(64)
        } else {
            world.activation_digest()
        };
        write_keys(&world, &entry, &store_key, &activation)?;
        let job = probe_job(&world)?;
        let ran = world.run(&job, &[])?;
        ensure!(ran.has_line("job succeeded"), "{wrong}\n{}", ran.stdout);
        ensure!(field(&ran, "tool") == "unset", "{wrong}\n{}", ran.stdout);
        ensure!(
            !world.mise_calls().is_empty(),
            "{wrong}: the wrong-key index was replayed"
        );
    }
    Ok(())
}
