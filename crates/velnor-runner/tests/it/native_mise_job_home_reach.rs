// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::time::{Duration, Instant};

use anyhow::{Result, ensure};

use crate::mise_double::each_row;
use crate::mise_job_home::{unfilled, untouched};
use crate::mise_world::{World, assert_failed};
use crate::native_mise_job_home_store::{double_server, plant, run_job};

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
