// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};

use crate::exec_support::Ran;
use crate::mise_job_home::{link_refusal, tree, unfilled};
use crate::mise_world::{World, assert_failed};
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
fn mise_action_refuses_a_shims_directory_swapped_for_a_link_after_the_first_check() -> Result<()> {
    let world = unfilled()?;
    let outside = world.outside()?;
    let shims = world.temp().join("mise-shims");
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
    let world = unfilled()?;
    let planted = world.job_binary_dir().join("git");
    std::fs::create_dir_all(world.job_binary_dir())?;
    std::fs::write(&planted, "#!/bin/sh\n")?;
    std::fs::set_permissions(&planted, std::fs::Permissions::from_mode(0o755))?;
    let ran = run_job(&world, &double_server()?)?;
    assert_failed(&ran, &beside_refusal(&world, "git"));
    ensure!(
        world.mise_calls().is_empty(),
        "mise ran: {:?}",
        world.mise_calls()
    );
    Ok(())
}

#[test]
fn mise_action_refuses_an_executable_planted_next_to_the_job_mise_binary_between_calls()
-> Result<()> {
    let world = unfilled()?;
    let plant_git = format!(
        "printf '#!/bin/sh\\n' > '{git}'\nchmod 755 '{git}'",
        git = world.job_binary_dir().join("git").display()
    );
    world.arm_hooks(&[("config", &plant_git)])?;
    let ran = run_job(&world, &double_server()?)?;
    assert_failed(&ran, &beside_refusal(&world, "git"));
    untouched(&world, &ran)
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
