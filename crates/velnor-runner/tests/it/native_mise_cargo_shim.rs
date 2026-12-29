// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;

use anyhow::{Context, Result, ensure};

use crate::mise_double::each_row;
use crate::mise_mbx::{PINNED_MBX, plant_executable, routed_config, routed_lock};
use crate::mise_real::canonical;
use crate::mise_world::{World, assert_failed, job_fixture};

#[derive(Clone, Copy, Debug)]
enum Escape {
    LinkedOutOfStore,
    LinkedToSiblingTool,
    OutsideStore,
    SiblingTool,
    DotDot,
    NotAFile,
}

pub(crate) fn routed_world() -> Result<World> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace_with_lock(&routed_config(), &routed_lock())?;
    world.install_store_homes()?;
    Ok(world)
}

fn relink(entry: &Path, target: &Path) -> Result<()> {
    std::fs::remove_file(entry).context("remove the mise bin")?;
    std::os::unix::fs::symlink(target, entry).context("relink the mise bin")
}

#[test]
fn mise_action_refuses_a_pinned_mbx_that_is_not_inside_the_mbx_tools_root() -> Result<()> {
    let rows = [
        Escape::LinkedOutOfStore,
        Escape::LinkedToSiblingTool,
        Escape::OutsideStore,
        Escape::SiblingTool,
        Escape::DotDot,
        Escape::NotAFile,
    ];
    each_row(&rows, |escape| {
        let world = routed_world()?;
        let entry = world.plant_pinned_mbx()?;
        let root = world.pinned_mbx_root();
        let sibling = world.data_dir().join("installs/mbxhost/1.0.0/mbx");
        let outside = world.root.join("elsewhere/mbx");
        let provider = |listed: &Path| {
            format!(
                "mise policy: mbx {} is not provided by tool 'mr-boxington' under {}",
                listed.display(),
                root.display()
            )
        };
        let expected = match escape {
            Escape::LinkedOutOfStore => {
                plant_executable(&outside, PINNED_MBX)?;
                relink(&entry, &outside)?;
                provider(&entry)
            }
            Escape::LinkedToSiblingTool => {
                plant_executable(&sibling, PINNED_MBX)?;
                relink(&entry, &sibling)?;
                provider(&entry)
            }
            Escape::OutsideStore => {
                plant_executable(&outside, PINNED_MBX)?;
                world.configure_double(&[("WHICH", &outside.display().to_string())])?;
                provider(&outside)
            }
            Escape::SiblingTool => {
                let listed = world
                    .data_dir()
                    .join("installs/mbxhost/1.0.0/.mise-bins/mbx");
                plant_executable(&listed, PINNED_MBX)?;
                world.configure_double(&[("WHICH", &listed.display().to_string())])?;
                provider(&listed)
            }
            Escape::DotDot => {
                let target = world.data_dir().join("installs/mr-boxington/mbxhost/mbx");
                plant_executable(&target, PINNED_MBX)?;
                let listed = root.join(".mise-bins/../../mbxhost/mbx");
                world.configure_double(&[("WHICH", &listed.display().to_string())])?;
                provider(&listed)
            }
            Escape::NotAFile => {
                let listed = root.join(".mise-bins");
                world.configure_double(&[("WHICH", &listed.display().to_string())])?;
                format!(
                    "mise policy: mbx {} is not an executable file",
                    canonical(&listed).display()
                )
            }
        };
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(&ran, &expected);
        Ok(())
    })
}

#[test]
fn mise_action_writes_the_cargo_shim_after_its_last_mise_invocation() -> Result<()> {
    let world = routed_world()?;
    world.plant_pinned_mbx()?;
    let marker = world.root.join("shim-seen-by-mise");
    let hook = world.root.join("hook.sh");
    world.allow_mise_writes(world.root.clone());
    std::fs::write(
        &hook,
        format!(
            "control=$(dirname \"$MISE_CEILING_PATHS\")\n[ ! -e \"$control/command-wrappers/bin/cargo\" ] || touch '{}'\n",
            marker.display()
        ),
    )
    .context("write the hook")?;
    let hooked = hook.display().to_string();
    world.configure_double(&[
        ("HOOK_which", &hooked),
        ("HOOK_where", &hooked),
        ("HOOK_env", &hooked),
        ("HOOK_install", &hooked),
        ("HOOK_config", &hooked),
    ])?;
    let job = world.with_final_script(
        &job_fixture("mise_action_ok"),
        "d=$(printf '%s\\n' \"$PATH\" | tr ':' '\\n' | grep '/command-wrappers/bin$' | head -n1)\ntest -n \"$d\" && test -f \"$d/cargo\" && test ! -L \"$d/cargo\" && test -x \"$d/cargo\" && echo shim-ok",
    )?;
    let ran = world.run(&job, &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        ran.has_line("shim-ok"),
        "no cargo shim on PATH: {}",
        ran.stdout
    );
    ensure!(!marker.exists(), "a mise invocation saw the cargo shim");
    ensure!(
        world.calls().iter().any(|call| call.argv == "env --json"),
        "mise env --json did not run"
    );
    Ok(())
}
