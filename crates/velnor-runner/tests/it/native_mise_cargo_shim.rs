// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};

use crate::mise_double::each_row;
use crate::mise_mbx::{PINNED_MBX, plant_executable, routed_config, routed_lock};
use crate::mise_real::canonical;
use crate::mise_world::{World, assert_failed, job_fixture};

#[derive(Clone, Copy, Debug)]
enum Escape {
    LinkedOut,
    ResolvedElsewhere,
    SiblingTool,
}

fn routed_world() -> Result<World> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace_with_lock(&routed_config(), &routed_lock())?;
    world.install_store_homes()?;
    Ok(world)
}

#[test]
fn mise_action_refuses_a_pinned_mbx_that_is_not_the_one_the_mbx_tool_provides() -> Result<()> {
    let rows = [
        Escape::LinkedOut,
        Escape::ResolvedElsewhere,
        Escape::SiblingTool,
    ];
    each_row(&rows, |escape| {
        let world = routed_world()?;
        let entry = world.pinned_mbx();
        let expected = match escape {
            Escape::LinkedOut => {
                let outside = world.root.join("elsewhere/mbx");
                plant_executable(&outside, PINNED_MBX)?;
                std::fs::create_dir_all(entry.parent().context("the mbx parent")?)
                    .context("create the install")?;
                std::os::unix::fs::symlink(&outside, &entry).context("link out of the store")?;
                format!(
                    "mise policy: PATH entry {} resolves to {} outside the read-only tools store",
                    entry.display(),
                    canonical(&outside).display()
                )
            }
            Escape::ResolvedElsewhere | Escape::SiblingTool => {
                let provider = match escape {
                    Escape::SiblingTool => world.data_dir().join("installs/mbxhost/1.0.0/bin/mbx"),
                    _ => world.root.join("elsewhere/mbx"),
                };
                plant_executable(&provider, PINNED_MBX)?;
                world.configure_double(&[("WHICH", &provider.display().to_string())])?;
                format!(
                    "mise policy: mbx {} is not provided by tool 'mr-boxington' at {}",
                    provider.display(),
                    entry.display()
                )
            }
        };
        let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
        assert_failed(&ran, &expected);
        ensure!(
            !world.temp().join("command-wrappers").exists(),
            "{escape:?}: a cargo shim was written"
        );
        Ok(())
    })
}

#[test]
fn mise_action_writes_the_cargo_shim_after_its_last_mise_invocation() -> Result<()> {
    let world = routed_world()?;
    world.plant_pinned_mbx()?;
    let shim = world.temp().join("command-wrappers/bin/cargo");
    let marker = world.root.join("shim-seen-by-mise");
    let hook = world.root.join("hook.sh");
    std::fs::write(
        &hook,
        format!(
            "[ ! -e '{}' ] || touch '{}'\n",
            shim.display(),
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
    let ran = world.run(&job_fixture("mise_action_ok"), &[])?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(shim.is_file(), "no cargo shim at {}", shim.display());
    ensure!(!marker.exists(), "a mise invocation saw the cargo shim");
    ensure!(
        world.calls().iter().any(|call| call.argv == "env --json"),
        "mise env --json did not run"
    );
    Ok(())
}
