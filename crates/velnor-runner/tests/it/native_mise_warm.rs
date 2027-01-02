// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context as _, Result, ensure};

use crate::mise_double::prepared;
use crate::mise_index::{Entry, INDEX, write};
use crate::mise_store::{Ancestor, StoreMode};
use crate::mise_world::{World, job_fixture};

type SwitchRow = (
    &'static str,
    &'static [(&'static str, &'static str)],
    bool,
    bool,
    bool,
);

#[test]
fn warm_tools_index_honors_the_switch_inputs() -> Result<()> {
    let rows: [SwitchRow; 4] = [
        ("default", &[], true, true, true),
        ("env off", &[("env", "false")], false, true, true),
        (
            "export_path off",
            &[("export_path", "false")],
            true,
            false,
            false,
        ),
        (
            "shims off",
            &[("add_shims_to_path", "false")],
            true,
            true,
            false,
        ),
    ];
    for (label, inputs, expect_env, expect_path, expect_shims) in rows {
        let world = prepared()?;
        let bin = world.binary_dir().join("tool-bin");
        let extra = world.binary_dir().join("zz-extra");
        std::fs::create_dir_all(&extra)?;
        let mut entry = Entry::bin(&bin);
        entry.bin_dirs.push(extra.to_string_lossy().into_owned());
        entry.env_exports = vec![("RUSTUP_TOOLCHAIN".to_owned(), "stable".to_owned())];
        write(&world, &entry)?;
        let mut job = job_fixture("mise_action_ok");
        for (name, value) in inputs {
            job = world.with_input(&job, name, value)?;
        }
        let job = world.with_final_script(
            &job,
            "echo \"rustup=${RUSTUP_TOOLCHAIN-unset}\"; echo \"path=$PATH\"",
        )?;
        let ran = world.run(&job, &[])?;
        ensure!(ran.has_line("job succeeded"), "{label}\n{}", ran.stdout);
        let field = |name: &str| {
            ran.stdout
                .lines()
                .find_map(|line| line.strip_prefix(&format!("{name}=")))
                .unwrap_or_default()
                .to_owned()
        };
        let rustup = if expect_env { "stable" } else { "unset" };
        ensure!(field("rustup") == rustup, "{label}\n{}", ran.stdout);
        let path = field("path");
        let bin_text = world.binary_dir().to_string_lossy().into_owned();
        ensure!(path.contains(&bin_text) == expect_path, "{label}: {path}");
        ensure!(
            path.contains("mise-shims") == expect_shims,
            "{label}: {path}"
        );
        ensure!(
            world.mise_calls().is_empty(),
            "{label}: {:?}",
            world.mise_calls()
        );
    }
    Ok(())
}

#[test]
fn warm_tools_index_writes_the_pinned_mbx_cargo_shim() -> Result<()> {
    let mut world = World::new()?;
    world.store_mode = StoreMode::Loose(Ancestor::Tools, 0o755);
    world.install_mise()?;
    world.init_workspace_with_lock(
        &crate::mise_mbx::routed_config(),
        &crate::mise_mbx::routed_lock(),
    )?;
    world.install_store_homes()?;
    world.plant_pinned_mbx()?;
    world.configure_double(&[
        ("LS_JSON", r#"{"rust":[{"version":"1.90.0"}]}"#),
        ("EXTRA_ENV_NAME", "RUSTUP_TOOLCHAIN"),
        ("EXTRA_ENV_VALUE", "stable"),
    ])?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), "echo slow-ok")?;
    let ran = world.run(&job, &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    let index = std::fs::read_dir(world.index_parent())?
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .map(|directory| directory.join(INDEX))
        .find(|path| path.is_file())
        .with_context(|| {
            format!(
                "the slow run did not publish the tools index\n{}",
                ran.stdout
            )
        })?;
    let key = index
        .parent()
        .and_then(|parent| parent.file_name())
        .and_then(|name| name.to_str())
        .context("the published index key")?
        .to_owned();
    let calls = world.mise_calls().len();
    world.store_mode = StoreMode::Sealed;
    let job = world.with_final_script(
        &job_fixture("mise_action_ok"),
        "d=$(printf '%s\\n' \"$PATH\" | tr ':' '\\n' | grep '/command-wrappers/bin$' | head -n1)\ntest -n \"$d\" && test -f \"$d/cargo\" && test ! -L \"$d/cargo\" && test -x \"$d/cargo\" && echo shim-ok\ncargo --version",
    )?;
    let ran = world.run(&job, &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        ran.has_line("shim-ok"),
        "no cargo shim on PATH: {}",
        ran.stdout
    );
    ensure!(
        ran.stdout.contains("PINNED-MBX shim=1 args=--version"),
        "{}",
        ran.stdout
    );
    ensure!(
        ran.has_line(&format!("velnor: tools {key} ready (installed nothing)")),
        "{}",
        ran.stdout
    );
    ensure!(
        world.mise_calls().len() == calls,
        "the warm run ran mise: {:?}",
        world.mise_calls()
    );
    Ok(())
}
