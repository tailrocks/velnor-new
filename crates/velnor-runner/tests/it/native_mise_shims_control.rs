// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use crate::exec_support::Ran;
use crate::mise_double::each_row;
use crate::mise_job_home::{
    BASE_URL, DIGEST, double_digest, escape_refusal, link_refusal, unfilled, untouched,
};
use crate::mise_server::Server;
use crate::mise_world::{VERSION, World, job_fixture};
use crate::native_mise_job_home_store::double_server;

const CONTROL_MARKER: &str = "control-path";

fn capture_control(body: &str) -> String {
    format!(
        "control=$(dirname \"$(dirname \"$GITHUB_ENV\")\")\nprintf '%s' \"$control\" > \"$GITHUB_WORKSPACE/{CONTROL_MARKER}\"\n{body}"
    )
}

fn read_control(world: &World) -> Result<PathBuf> {
    Ok(PathBuf::from(std::fs::read_to_string(
        world.workspace().join(CONTROL_MARKER),
    )?))
}

fn shims_in(control: &Path) -> PathBuf {
    control.join("mise-shims")
}

fn assert_no_temp_shims(world: &World) -> Result<()> {
    let stale = world.temp().join("mise-shims");
    ensure!(
        std::fs::symlink_metadata(&stale).is_err(),
        "the shims directory was created outside the control directory: {}",
        stale.display()
    );
    Ok(())
}

fn run_with_leading(world: &World, server: &Server, body: &str) -> Result<Ran> {
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let job = world.with_leading_script(&job, &capture_control(body))?;
    world.run_downloading(&job, server)
}

fn assert_failed_at(ran: &Ran, expected: &str, step: usize) {
    assert!(ran.has_line(expected), "{expected}\n{}", ran.stdout);
    assert!(
        ran.has_line(&format!("step {step} failed")),
        "{}",
        ran.stdout
    );
    assert!(ran.has_line("job failed"), "{}", ran.stdout);
    assert_eq!(ran.code, Some(1));
}

#[test]
fn mise_action_refuses_a_shims_directory_planted_as_a_link() -> Result<()> {
    let world = unfilled()?;
    let outside = world.outside()?;
    world.arm_hooks(&[("install", ": > \"$MISE_SHIMS_DIR/probe\"")])?;
    let plant = format!("ln -s '{}' \"$control/mise-shims\"", outside.display());
    let ran = run_with_leading(&world, &double_server()?, &plant)?;
    let shims = shims_in(&read_control(&world)?);
    assert_failed_at(&ran, &link_refusal(&shims), 2);
    untouched(&world, &ran)?;
    assert_no_temp_shims(&world)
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
    let plant = format!(
        "mkdir -p \"$control/mise-shims\"\nln -s '{}' \"$control/mise-shims/node\"\nln -s '{}' \"$control/mise-shims/npm\"",
        raw_binary.display(),
        canonical_binary.display()
    );
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let job = world.with_leading_script(&job, &capture_control(&plant))?;
    let server = double_server()?;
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
    let shims = shims_in(&read_control(&world)?);
    let recorded = world.calls().into_iter().next().context("a mise call")?;
    ensure!(
        recorded.env_value("MISE_SHIMS_DIR") == shims.display().to_string(),
        "{}",
        recorded.env_value("MISE_SHIMS_DIR")
    );
    assert_no_temp_shims(&world)
}

#[test]
fn mise_action_refuses_a_link_planted_inside_the_shims_directory() -> Result<()> {
    let cases = ["outside", "nested", "sibling", "store-to-shims"];
    each_row(&cases, |case| {
        let world = unfilled()?;
        let outside = world.outside()?;
        let outside_target = outside.join("probe");
        let job_binary = world.job_binary();
        let sibling = world.job_binary_dir().join("double.conf");
        let installs = world.installs();
        let installs_link = installs.join("escape-to-shims");
        let body = match case {
            "outside" => format!(
                "mkdir -p \"$control/mise-shims\"\nln -s '{}' \"$control/mise-shims/tool\"",
                outside_target.display()
            ),
            "nested" => format!(
                "mkdir -p \"$control/mise-shims/sub\"\nln -s '{}' \"$control/mise-shims/sub/node\"",
                job_binary.display()
            ),
            "sibling" => format!(
                "mkdir -p \"$control/mise-shims\"\nln -s '{}' \"$control/mise-shims/other\"",
                sibling.display()
            ),
            "store-to-shims" => format!(
                "mkdir -p \"$control/mise-shims\" '{}'\nln -s \"$control/mise-shims\" '{}'",
                installs.display(),
                installs_link.display()
            ),
            other => bail!("unexpected case {other}"),
        };
        world.arm_hooks(&[("install", ": > \"$MISE_SHIMS_DIR/tool\"")])?;
        let ran = run_with_leading(&world, &double_server()?, &body)?;
        let shims = shims_in(&read_control(&world)?);
        let link = match case {
            "outside" => shims.join("tool"),
            "nested" => shims.join("sub/node"),
            "sibling" => shims.join("other"),
            "store-to-shims" => installs_link,
            other => bail!("unexpected case {other}"),
        };
        assert_failed_at(&ran, &escape_refusal(&link), 2);
        ensure!(
            world.mise_calls().is_empty(),
            "{case}: mise ran: {:?}",
            world.mise_calls()
        );
        untouched(&world, &ran)?;
        assert_no_temp_shims(&world)
    })
}

#[test]
fn mise_action_refuses_a_shims_directory_swapped_for_a_link_after_the_first_check() -> Result<()> {
    let world = unfilled()?;
    let outside = world.outside()?;
    world.allow_mise_writes(world.root.clone());
    let swap = format!(
        "rm -rf \"$MISE_SHIMS_DIR\"\nln -s '{}' \"$MISE_SHIMS_DIR\"",
        outside.display()
    );
    world.arm_hooks(&[
        ("config", &swap),
        ("install", ": > \"$MISE_SHIMS_DIR/probe\""),
    ])?;
    let ran = run_with_leading(&world, &double_server()?, "")?;
    let shims = shims_in(&read_control(&world)?);
    assert_failed_at(&ran, &link_refusal(&shims), 2);
    untouched(&world, &ran)?;
    assert_no_temp_shims(&world)
}

fn shim_refusal(path: &Path) -> String {
    format!(
        "mise policy: {} is not a symlink to the mise binary; refusing to keep it in the shims directory",
        path.display()
    )
}

fn later_path_has_shims(ran: &Ran, shims: &Path) -> bool {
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
        let body = match name {
            "directory" => format!("mkdir -p \"$control/mise-shims/{name}\""),
            "executable" => format!(
                "mkdir -p \"$control/mise-shims\"\nprintf '#!/bin/sh\\n' > \"$control/mise-shims/{name}\"\nchmod 755 \"$control/mise-shims/{name}\""
            ),
            "plain" => format!(
                "mkdir -p \"$control/mise-shims\"\nprintf '#!/bin/sh\\n' > \"$control/mise-shims/{name}\""
            ),
            other => bail!("unexpected case {other}"),
        };
        let ran = run_with_leading(&world, &double_server()?, &body)?;
        let entry = shims_in(&read_control(&world)?).join(name);
        assert_failed_at(&ran, &shim_refusal(&entry), 2);
        ensure!(
            world.mise_calls().is_empty(),
            "{name}: mise ran: {:?}",
            world.mise_calls()
        );
        untouched(&world, &ran)?;
        assert_no_temp_shims(&world)
    })
}

#[test]
fn mise_action_refuses_an_executable_shim_created_by_install_before_export() -> Result<()> {
    let world = unfilled()?;
    world.arm_hooks(&[(
        "install",
        "printf '#!/bin/sh\\n' > \"$MISE_SHIMS_DIR/tool\"\nchmod 755 \"$MISE_SHIMS_DIR/tool\"",
    )])?;
    let job = world.with_final_condition(&job_fixture("mise_action_ok"), "always()")?;
    let job = world.with_final_script(&job, "echo \"later_path=$PATH\"")?;
    let job = world.with_leading_script(&job, &capture_control(""))?;
    let ran = world.run_downloading(&job, &double_server()?)?;
    let shims = shims_in(&read_control(&world)?);
    assert_failed_at(&ran, &shim_refusal(&shims.join("tool")), 2);
    ensure!(
        !later_path_has_shims(&ran, &shims),
        "the shims directory was published\n{}",
        ran.stdout
    );
    assert_no_temp_shims(&world)
}

#[test]
fn mise_action_refuses_an_executable_shim_created_by_env_and_exports_no_path() -> Result<()> {
    let world = unfilled()?;
    world.arm_hooks(&[(
        "env",
        "printf '#!/bin/sh\\n' > \"$MISE_SHIMS_DIR/tool\"\nchmod 755 \"$MISE_SHIMS_DIR/tool\"",
    )])?;
    let job = world.with_final_condition(&job_fixture("mise_action_ok"), "always()")?;
    let job = world.with_final_script(&job, "echo \"later_path=$PATH\"")?;
    let job = world.with_leading_script(&job, &capture_control(""))?;
    let ran = world.run_downloading(&job, &double_server()?)?;
    let shims = shims_in(&read_control(&world)?);
    assert_failed_at(&ran, &shim_refusal(&shims.join("tool")), 2);
    ensure!(
        !later_path_has_shims(&ran, &shims),
        "the shims directory was published\n{}",
        ran.stdout
    );
    assert_no_temp_shims(&world)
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
    let job = world.with_final_condition(&job_fixture("mise_action_ok"), "always()")?;
    let job = world.with_final_script(&job, "echo \"later_path=$PATH\"")?;
    let job = world.with_leading_script(&job, &capture_control(""))?;
    let ran = world.run(&job, &[])?;
    let shims = shims_in(&read_control(&world)?);
    assert_failed_at(&ran, &shim_refusal(&shims.join("tool")), 2);
    ensure!(
        !later_path_has_shims(&ran, &shims),
        "the shims directory was published\n{}",
        ran.stdout
    );
    assert_no_temp_shims(&world)
}
