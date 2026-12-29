// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::{PermissionsExt, symlink};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, ensure};

use crate::exec_support::Ran;
use crate::mise_double::each_row;
use crate::mise_job_home::{
    BASE_URL, DIGEST, double_digest, escape_refusal, link_refusal, tree, unfilled,
};
use crate::mise_world::{VERSION, World, assert_failed, job_fixture};
use crate::native_mise_job_home_store::{double_server, plant, run_job};

fn untouched(world: &World, ran: &Ran) -> Result<()> {
    let outside = world.outside()?;
    ensure!(
        !world.install_ran(),
        "mise install ran: {:?}",
        world.mise_calls()
    );
    ensure!(
        tree(&outside)?.len() == 1,
        "the outside directory changed: {:?}\n{}",
        tree(&outside)?,
        ran.stdout
    );
    Ok(())
}

#[test]
fn mise_action_refuses_a_shims_directory_planted_as_a_link() -> Result<()> {
    let world = unfilled()?;
    let outside = world.outside()?;
    let shims = world.temp().join("mise-shims");
    plant(&shims, &outside)?;
    world.arm_hooks(&[("install", ": > \"$MISE_SHIMS_DIR/probe\"")])?;
    let ran = run_job(&world, &double_server()?)?;
    assert_failed(&ran, &link_refusal(&shims));
    untouched(&world, &ran)
}

#[test]
fn mise_action_accepts_mise_binary_shim_symlinks() -> Result<()> {
    let world = unfilled()?;
    world.arm_probe()?;
    let alias = world.root.join("alias");
    symlink(&world.root, &alias)?;
    let given_home = alias.join("home");
    let raw_binary = given_home
        .join(".local/share/velnor/mise")
        .join(VERSION)
        .join("mise");
    let canonical_binary = std::fs::canonicalize(world.home())?
        .join(".local/share/velnor/mise")
        .join(VERSION)
        .join("mise");
    ensure!(raw_binary != canonical_binary, "spellings did not differ");
    let shims = world.temp().join("mise-shims");
    plant(&shims.join("node"), &raw_binary)?;
    plant(&shims.join("npm"), &canonical_binary)?;
    let server = double_server()?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let digest = double_digest()?;
    let base = server.base();
    let home_text = given_home.display().to_string();
    let ran = world.run(
        &job,
        &[
            (BASE_URL, base.as_str()),
            (DIGEST, digest.as_str()),
            ("HOME", home_text.as_str()),
        ],
    )?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    Ok(())
}

#[test]
fn mise_action_refuses_a_link_planted_inside_the_shims_directory() -> Result<()> {
    let cases = ["outside", "nested", "sibling", "store-to-shims"];
    each_row(&cases, |case| {
        let world = unfilled()?;
        let outside = world.outside()?;
        let shims = world.temp().join("mise-shims");
        world.arm_hooks(&[("install", ": > \"$MISE_SHIMS_DIR/tool\"")])?;
        let link = match case {
            "outside" => {
                let link = shims.join("tool");
                plant(&link, outside.join("probe"))?;
                link
            }
            "nested" => {
                let link = shims.join("sub/node");
                plant(&link, world.job_binary())?;
                link
            }
            "sibling" => {
                let link = shims.join("other");
                plant(&link, world.job_binary_dir().join("double.conf"))?;
                link
            }
            "store-to-shims" => {
                std::fs::create_dir_all(&shims)?;
                let link = world.installs().join("escape-to-shims");
                plant(&link, &shims)?;
                link
            }
            other => anyhow::bail!("unexpected case {other}"),
        };
        let ran = run_job(&world, &double_server()?)?;
        assert_failed(&ran, &escape_refusal(&link));
        ensure!(
            world.mise_calls().is_empty(),
            "{case}: mise ran: {:?}",
            world.mise_calls()
        );
        untouched(&world, &ran)
    })
}

#[test]
fn mise_action_refuses_a_shims_directory_swapped_for_a_link_after_the_first_check() -> Result<()> {
    let world = unfilled()?;
    let outside = world.outside()?;
    let shims = world.temp().join("mise-shims");
    world.allow_mise_writes(world.temp());
    let swap = format!(
        "rm -rf \"$MISE_SHIMS_DIR\"\nln -s '{}' \"$MISE_SHIMS_DIR\"",
        outside.display()
    );
    world.arm_hooks(&[
        ("config", &swap),
        ("install", ": > \"$MISE_SHIMS_DIR/probe\""),
    ])?;
    let ran = run_job(&world, &double_server()?)?;
    ensure!(
        std::fs::symlink_metadata(&shims)?.is_symlink(),
        "the config hook did not swap the shims directory: {}",
        ran.stdout
    );
    assert_failed(&ran, &link_refusal(&shims));
    untouched(&world, &ran)
}

fn beside_refusal(world: &World, name: &str) -> String {
    format!(
        "mise policy: {} holds {name} next to the verified mise binary; refusing to run mise with it on the PATH",
        world.job_binary_dir().display()
    )
}

#[test]
fn mise_action_refuses_an_executable_planted_next_to_the_job_mise_binary() -> Result<()> {
    let cases = ["git", "tool-bin"];
    each_row(&cases, |name| {
        let world = unfilled()?;
        world.configure_job_double(&[])?;
        let planted = world.job_binary_dir().join(name);
        if name == "tool-bin" {
            std::fs::create_dir(&planted)?;
        } else {
            std::fs::write(&planted, "#!/bin/sh\n")?;
            std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(0o755))?;
        }
        let ran = run_job(&world, &double_server()?)?;
        assert_failed(&ran, &beside_refusal(&world, name));
        ensure!(
            world.mise_calls().is_empty(),
            "{name}: mise ran: {:?}",
            world.mise_calls()
        );
        Ok(())
    })
}

#[test]
fn mise_action_refuses_an_executable_planted_next_to_the_job_mise_binary_between_calls()
-> Result<()> {
    const UUID_PARTIAL: &str = ".mise-download-00000000-0000-4000-8000-000000000000";
    let cases = [
        ("git", false),
        (".mise-download-git", false),
        (UUID_PARTIAL, false),
        (UUID_PARTIAL, true),
    ];
    each_row(&cases, |(name, as_link)| {
        let world = unfilled()?;
        world.allow_mise_writes(world.job_binary_dir());
        let path = world.job_binary_dir().join(name);
        let plant_script = if as_link {
            format!("ln -s double.conf '{}'", path.display())
        } else {
            format!(
                "printf '#!/bin/sh\\n' > '{p}'\nchmod 755 '{p}'",
                p = path.display()
            )
        };
        world.arm_hooks(&[("config", &plant_script)])?;
        let ran = run_job(&world, &double_server()?)?;
        assert_failed(&ran, &beside_refusal(&world, name));
        untouched(&world, &ran)
    })
}

#[test]
fn mise_action_refuses_an_executable_uuid_partial_file_next_to_the_job_mise_binary() -> Result<()> {
    const UUID_PARTIAL: &str = ".mise-download-00000000-0000-4000-8000-000000000000";
    let world = unfilled()?;
    world.allow_mise_writes(world.job_binary_dir());
    let partial = world.job_binary_dir().join(UUID_PARTIAL);
    let plant_partial = format!(
        "printf '#!/bin/sh\\n' > '{p}'\nchmod 755 '{p}'",
        p = partial.display()
    );
    world.arm_hooks(&[("config", &plant_partial)])?;
    let ran = run_job(&world, &double_server()?)?;
    assert_failed(&ran, &beside_refusal(&world, UUID_PARTIAL));
    untouched(&world, &ran)
}

fn shim_refusal(path: &std::path::Path) -> String {
    format!(
        "mise policy: {} is not a symlink to the mise binary; refusing to keep it in the shims directory",
        path.display()
    )
}

fn later_path_has_shims(ran: &Ran, shims: &std::path::Path) -> bool {
    let needle = shims.display().to_string();
    ran.lines()
        .iter()
        .filter_map(|line| line.strip_prefix("later_path="))
        .any(|path| path.split(':').any(|entry| entry == needle))
}

#[test]
fn mise_action_refuses_non_symlink_shim_entries() -> Result<()> {
    let cases = ["executable", "plain", "directory"];
    each_row(&cases, |name| {
        let world = unfilled()?;
        world.configure_job_double(&[])?;
        let entry = world.temp().join("mise-shims").join(name);
        std::fs::create_dir_all(entry.parent().context("a shim has a parent")?)?;
        if name == "directory" {
            std::fs::create_dir_all(&entry)?;
        } else {
            std::fs::write(&entry, "#!/bin/sh\n")?;
            if name == "executable" {
                std::fs::set_permissions(&entry, std::fs::Permissions::from_mode(0o755))?;
            }
        }
        let ran = run_job(&world, &double_server()?)?;
        assert_failed(&ran, &shim_refusal(&entry));
        ensure!(
            world.mise_calls().is_empty(),
            "{name}: mise ran: {:?}",
            world.mise_calls()
        );
        untouched(&world, &ran)
    })
}

#[test]
fn mise_action_refuses_an_executable_shim_created_by_install_before_export() -> Result<()> {
    let world = unfilled()?;
    world.arm_hooks(&[(
        "install",
        "printf '#!/bin/sh\\n' > \"$MISE_SHIMS_DIR/tool\"\nchmod 755 \"$MISE_SHIMS_DIR/tool\"",
    )])?;
    let shims = world.temp().join("mise-shims");
    let job = world.with_final_condition(&job_fixture("mise_action_ok"), "always()")?;
    let job = world.with_final_script(&job, "echo \"later_path=$PATH\"")?;
    let ran = world.run_downloading(&job, &double_server()?)?;
    assert_failed(&ran, &shim_refusal(&shims.join("tool")));
    ensure!(
        !later_path_has_shims(&ran, &shims),
        "the shims directory was published\n{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn mise_action_refuses_an_executable_shim_created_by_env_and_exports_no_path() -> Result<()> {
    let world = unfilled()?;
    world.arm_hooks(&[(
        "env",
        "printf '#!/bin/sh\\n' > \"$MISE_SHIMS_DIR/tool\"\nchmod 755 \"$MISE_SHIMS_DIR/tool\"",
    )])?;
    let shims = world.temp().join("mise-shims");
    let job = world.with_final_condition(&job_fixture("mise_action_ok"), "always()")?;
    let job = world.with_final_script(&job, "echo \"later_path=$PATH\"")?;
    let ran = world.run_downloading(&job, &double_server()?)?;
    assert_failed(&ran, &shim_refusal(&shims.join("tool")));
    ensure!(
        !later_path_has_shims(&ran, &shims),
        "the shims directory was published\n{}",
        ran.stdout
    );
    Ok(())
}

#[test]
fn mise_action_refuses_an_executable_shim_created_by_env_for_the_host_source() -> Result<()> {
    let world = World::new()?;
    world.install_mise()?;
    world.init_workspace(true)?;
    let hook = world.root.join("hook-env.sh");
    std::fs::write(
        &hook,
        "printf '#!/bin/sh\\n' > \"$MISE_SHIMS_DIR/tool\"\nchmod 755 \"$MISE_SHIMS_DIR/tool\"\n",
    )?;
    let hooked = hook.display().to_string();
    world.configure_double(&[("HOOK_env", &hooked)])?;
    let shims = world.temp().join("mise-shims");
    let job = world.with_final_condition(&job_fixture("mise_action_ok"), "always()")?;
    let job = world.with_final_script(&job, "echo \"later_path=$PATH\"")?;
    let ran = world.run(&job, &[])?;
    assert_failed(&ran, &shim_refusal(&shims.join("tool")));
    ensure!(
        !later_path_has_shims(&ran, &shims),
        "the shims directory was published\n{}",
        ran.stdout
    );
    Ok(())
}

const CHAIN: usize = 30;
const FAN: usize = 3000;
const BUDGET: Duration = Duration::from_secs(20);

#[test]
fn mise_action_checks_many_links_into_one_long_chain_in_linear_time() -> Result<()> {
    let world = unfilled()?;
    world.arm_probe()?;
    let chain = world.installs().join("chain");
    std::fs::create_dir_all(chain.join("d"))?;
    let detour = "d/../".repeat(190);
    for index in 0..CHAIN {
        let next = if index + 1 == CHAIN {
            "d".to_owned()
        } else {
            format!("l{}", index + 1)
        };
        plant(&chain.join(format!("l{index}")), format!("{detour}{next}"))?;
    }
    for index in 0..FAN {
        plant(&chain.join(format!("p{index}")), "l0")?;
    }
    let started = Instant::now();
    let ran = run_job(&world, &double_server()?)?;
    let took = started.elapsed();
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(took < BUDGET, "the job took {took:?}");
    Ok(())
}
