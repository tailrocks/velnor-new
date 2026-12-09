// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use anyhow::{Context, Result, ensure};

use crate::mise_double::each_row;
use crate::mise_mbx::{PINNED_MBX, plant_executable, routed_config, routed_lock};
use crate::mise_real::{canonical, real_mise};
use crate::mise_repo::REPO_MISE_CONFIG;
use crate::mise_world::{World, assert_failed, git, job_fixture};
use crate::native_mise_readonly::{CARGO_SCRIPT, PINNED_OUTPUT, repository_world_with};

#[derive(Clone, Copy, Debug)]
enum Escape {
    LinkedOut,
    ResolvedElsewhere,
}

#[test]
fn mise_action_routes_cargo_to_the_pinned_mbx_whatever_a_committed_bin_holds() -> Result<()> {
    let real = real_mise(&World::new()?)?;
    let config = format!("{REPO_MISE_CONFIG}\n[env]\n_.path = [\"bin\"]\n");
    let world = repository_world_with(&real, None, &config)?;
    world.plant_pinned_mbx()?;
    let marker = world.root.join("decoy-ran");
    let workspace = world.workspace();
    let decoy = format!("#!/bin/sh\ntouch {}\necho DECOY\n", marker.display());
    plant_executable(&workspace.join("bin/mbx"), &decoy)?;
    git(&workspace, &["add", "bin/mbx"])?;
    git(&workspace, &["commit", "--quiet", "--message", "decoy"])?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), CARGO_SCRIPT)?;
    world.seal_read_only()?;
    let ran = World::finish(world.start_clean(&job, &[])?)?;
    ensure!(
        ran.has_line("job succeeded") && ran.code == Some(0),
        "({}) {}",
        real.version,
        ran.stdout
    );
    ensure!(ran.has_line(PINNED_OUTPUT), "{}", ran.stdout);
    ensure!(!marker.exists(), "the committed bin/mbx ran");
    ensure!(!ran.stdout.contains("DECOY"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_refuses_a_pinned_mbx_that_is_not_inside_the_tools_store() -> Result<()> {
    each_row(&[Escape::LinkedOut, Escape::ResolvedElsewhere], |escape| {
        let world = World::new()?;
        world.install_mise()?;
        world.init_workspace_with_lock(&routed_config(), &routed_lock())?;
        world.install_store_homes()?;
        let outside = world.root.join("elsewhere/mbx");
        plant_executable(&outside, PINNED_MBX)?;
        let entry = world.pinned_mbx();
        let expected = match escape {
            Escape::LinkedOut => {
                std::fs::create_dir_all(entry.parent().context("the mbx parent")?)
                    .context("create the install")?;
                std::os::unix::fs::symlink(&outside, &entry).context("link out of the store")?;
                format!(
                    "mise policy: PATH entry {} resolves to {} outside the read-only tools store",
                    entry.display(),
                    canonical(&outside).display()
                )
            }
            Escape::ResolvedElsewhere => {
                world.configure_double(&[("WHICH", &outside.display().to_string())])?;
                format!(
                    "mise policy: mbx {} is outside the tools store",
                    outside.display()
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
