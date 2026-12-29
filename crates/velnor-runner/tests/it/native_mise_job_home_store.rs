// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

use crate::exec_support::Ran;
use crate::mise_double::each_row;
use crate::mise_job_home::{double_bytes, escape_refusal, link_refusal, tree, unfilled};
use crate::mise_server::{Reply, Server};
use crate::mise_world::{World, assert_failed, job_fixture};

pub(crate) fn double_server() -> Result<Server> {
    Server::serve(Reply::Body(double_bytes()?))
}

pub(crate) fn run_job(world: &World, server: &Server) -> Result<Ran> {
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    world.run_downloading(&job, server)
}

pub(crate) fn plant(link: &Path, target: impl AsRef<Path>) -> Result<()> {
    std::fs::create_dir_all(link.parent().context("a link has a parent")?)?;
    symlink(target, link).with_context(|| format!("link {}", link.display()))
}

fn refused_and_untouched(world: &World, ran: &Ran, refused: &[PathBuf]) -> Result<()> {
    let outside = world.outside()?;
    let Some(link) = refused
        .iter()
        .find(|link| ran.has_line(&escape_refusal(link)))
    else {
        bail!("no refusal names {refused:?}\n{}", ran.stdout);
    };
    assert_failed(ran, &escape_refusal(link));
    ensure!(
        !world.install_ran(),
        "mise install ran: {:?}",
        world.mise_calls()
    );
    ensure!(
        tree(&outside)?.len() == 1,
        "the outside directory changed: {:?}",
        tree(&outside)?
    );
    Ok(())
}

#[test]
fn mise_action_refuses_an_installs_link_and_the_outside_directory_stays_empty() -> Result<()> {
    let world = unfilled()?;
    world.arm_probe()?;
    let outside = world.outside()?;
    plant(&world.installs(), &outside)?;
    let ran = run_job(&world, &double_server()?)?;
    ensure!(
        !outside.join("probe").exists(),
        "the install wrote the probe through the installs link"
    );
    refused_and_untouched(&world, &ran, &[world.installs()])
}

type Planter = fn(&World) -> Result<Vec<PathBuf>>;

fn rustup_toolchains_to_outside(world: &World) -> Result<Vec<PathBuf>> {
    let link = world.home().join(".rustup/toolchains");
    plant(&link, world.outside()?)?;
    Ok(vec![link])
}

fn installs_rust_climbing_out(world: &World) -> Result<Vec<PathBuf>> {
    let link = world.installs().join("rust");
    plant(&link, "../../../../../outside")?;
    Ok(vec![link])
}

fn dotdot_through_a_link_to_a_store_root(world: &World) -> Result<Vec<PathBuf>> {
    let deep = world.home().join(".cargo/deep/dir");
    plant(&deep.join("a"), "../..")?;
    let link = deep.join("escape");
    plant(&link, "a/../outside")?;
    Ok(vec![link])
}

fn absolute_to_a_sibling_with_a_shared_prefix(world: &World) -> Result<Vec<PathBuf>> {
    let sibling = world.home().join(".cargo-evil");
    std::fs::create_dir_all(&sibling)?;
    let link = world.home().join(".cargo/bin/evil");
    plant(&link, &sibling)?;
    Ok(vec![link])
}

fn absolute_that_climbs_out_of_a_store_root(world: &World) -> Result<Vec<PathBuf>> {
    let link = world.home().join(".cargo/registry");
    plant(&link, world.home().join(".cargo/../.ssh"))?;
    Ok(vec![link])
}

fn absolute_to_an_outside_file(world: &World) -> Result<Vec<PathBuf>> {
    let file = world.root.join("outside-file");
    std::fs::write(&file, "")?;
    let link = world.installs().join("tool");
    plant(&link, &file)?;
    Ok(vec![link])
}

fn dangling_absolute_outside(world: &World) -> Result<Vec<PathBuf>> {
    let link = world.home().join(".rustup/settings.toml");
    plant(&link, world.outside()?.join("missing"))?;
    Ok(vec![link])
}

fn dangling_relative_that_climbs(world: &World) -> Result<Vec<PathBuf>> {
    let link = world.installs();
    std::fs::remove_dir(&link)?;
    plant(&link, "missing/../../../outside/pwn")?;
    Ok(vec![link])
}

fn dotdot_after_a_file(world: &World) -> Result<Vec<PathBuf>> {
    let dir = world.installs().join("tool");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("ok"), "")?;
    let link = dir.join("b");
    plant(&link, "ok/../outside")?;
    Ok(vec![link])
}

fn dotdot_after_a_link_to_a_file(world: &World) -> Result<Vec<PathBuf>> {
    let dir = world.installs().join("tool");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("ok"), "")?;
    plant(&dir.join("a"), "ok")?;
    let link = dir.join("b");
    plant(&link, "a/../outside")?;
    Ok(vec![link])
}

fn deep_dotdot_after_a_link_to_a_file(world: &World) -> Result<Vec<PathBuf>> {
    let dir = world.installs().join("tool");
    std::fs::create_dir_all(&dir)?;
    std::fs::write(dir.join("ok"), "")?;
    plant(&dir.join("a"), "ok")?;
    let link = dir.join("b");
    plant(&link, "a/../../../../outside")?;
    Ok(vec![link])
}

fn chain_of_two_links(world: &World) -> Result<Vec<PathBuf>> {
    let first = world.installs().join("a");
    let second = world.installs().join("b");
    plant(&first, "b")?;
    plant(&second, world.outside()?)?;
    Ok(vec![first, second])
}

fn loop_of_one_link(world: &World) -> Result<Vec<PathBuf>> {
    let link = world.installs().join("loop");
    plant(&link, "loop/x")?;
    Ok(vec![link])
}

#[test]
fn mise_action_refuses_a_link_below_a_store_root_that_leads_out() -> Result<()> {
    let cases: [(&str, Planter); 13] = [
        ("rustup toolchains", rustup_toolchains_to_outside),
        ("installs/rust", installs_rust_climbing_out),
        (
            "dotdot after a root link",
            dotdot_through_a_link_to_a_store_root,
        ),
        ("shared prefix", absolute_to_a_sibling_with_a_shared_prefix),
        ("absolute dotdot", absolute_that_climbs_out_of_a_store_root),
        ("outside file", absolute_to_an_outside_file),
        ("dangling absolute", dangling_absolute_outside),
        ("dangling relative", dangling_relative_that_climbs),
        ("dotdot after a file", dotdot_after_a_file),
        (
            "dotdot after a link to a file",
            dotdot_after_a_link_to_a_file,
        ),
        (
            "deep dotdot after a link to a file",
            deep_dotdot_after_a_link_to_a_file,
        ),
        ("chain", chain_of_two_links),
        ("loop", loop_of_one_link),
    ];
    each_row(&cases, |(name, planter)| {
        let world = unfilled()?;
        world.arm_probe()?;
        std::fs::create_dir_all(world.installs())?;
        let links = planter(&world)?;
        let ran = run_job(&world, &double_server()?)?;
        refused_and_untouched(&world, &ran, &links).with_context(|| name.to_owned())
    })
}

#[test]
fn mise_action_accepts_the_links_mise_and_rustup_make_inside_the_store() -> Result<()> {
    let world = unfilled()?;
    world.arm_probe()?;
    let home = world.home();
    let installs = world.installs();
    std::fs::create_dir_all(home.join(".cargo/bin"))?;
    std::fs::write(home.join(".cargo/bin/rustup"), "")?;
    plant(&home.join(".cargo/bin/cargo"), "rustup")?;
    plant(&installs.join("rust/1.2.3"), home.join(".cargo/bin"))?;
    std::fs::create_dir_all(installs.join("node/20.0.0/lib"))?;
    std::fs::write(installs.join("node/20.0.0/lib/npx-cli.js"), "")?;
    plant(&installs.join("node/20.0.0/bin/npx"), "../lib/npx-cli.js")?;
    plant(&installs.join("node/latest"), "./20.0.0")?;
    plant(&installs.join("node/20"), "missing-version")?;
    let ran = run_job(&world, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        std::fs::symlink_metadata(installs.join("probe"))?.is_file(),
        "the probe is not in the real installs directory"
    );
    Ok(())
}

#[test]
fn mise_action_accepts_a_deep_store_with_sibling_directories() -> Result<()> {
    let world = unfilled()?;
    world.arm_probe()?;
    let installs = world.installs();
    for branch in ["first", "second"] {
        let mut leaf = installs.join("tool").join(branch);
        for level in 0..10 {
            leaf.push(format!("d{level}"));
        }
        std::fs::create_dir_all(&leaf)?;
        std::fs::write(leaf.join("target"), "")?;
        plant(&leaf.join("link"), "target")?;
    }
    let ran = run_job(&world, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        std::fs::symlink_metadata(installs.join("probe"))?.is_file(),
        "the probe is not in the real installs directory"
    );
    Ok(())
}

#[test]
fn mise_action_refuses_an_installs_link_planted_during_download() -> Result<()> {
    let world = unfilled()?;
    let probe = ": > \"$MISE_DATA_DIR/installs/probe\"";
    world.arm_hooks(&[("config", probe), ("install", probe)])?;
    let outside = world.outside()?;
    let proof = world.root.join("hook-planted");
    let (link, target, planted) = (world.installs(), outside.clone(), proof.clone());
    let server = Server::serve(Reply::Hooked {
        before: Box::new(move || {
            if link.parent().is_some_and(Path::is_dir) && symlink(&target, &link).is_ok() {
                let _ = std::fs::write(&planted, "");
            }
        }),
        body: double_bytes()?,
    })?;
    let ran = run_job(&world, &server)?;
    ensure!(proof.is_file(), "the download hook planted nothing");
    ensure!(
        world.mise_calls().is_empty(),
        "mise ran after the link was planted: {:?}",
        world.mise_calls()
    );
    ensure!(!outside.join("probe").exists(), "the probe left the store");
    refused_and_untouched(&world, &ran, &[world.installs()])
}

#[test]
fn mise_action_refuses_an_installs_link_planted_after_the_first_check() -> Result<()> {
    let world = unfilled()?;
    let outside = world.outside()?;
    std::fs::create_dir_all(world.installs())?;
    let swap = format!(
        "rm -rf \"$MISE_DATA_DIR/installs\"\nln -s '{}' \"$MISE_DATA_DIR/installs\"",
        outside.display()
    );
    world.arm_hooks(&[
        ("config", &swap),
        ("install", ": > \"$MISE_DATA_DIR/installs/probe\""),
    ])?;
    let ran = run_job(&world, &double_server()?)?;
    ensure!(
        std::fs::symlink_metadata(world.installs())?.is_symlink(),
        "the config hook did not plant the link: {}",
        ran.stdout
    );
    ensure!(!outside.join("probe").exists(), "the probe left the store");
    refused_and_untouched(&world, &ran, &[world.installs()])
}

#[test]
fn mise_action_refuses_a_store_root_swapped_for_a_link_after_the_first_check() -> Result<()> {
    let world = unfilled()?;
    world.allow_mise_writes(world.home());
    let outside = world.outside()?;
    let rustup = world.home().join(".rustup");
    let swap = format!(
        "mv \"$MISE_RUSTUP_HOME\" \"$HOME/.rustup-old\"\nln -s '{}' \"$MISE_RUSTUP_HOME\"",
        outside.display()
    );
    world.arm_hooks(&[
        ("config", &swap),
        ("install", ": > \"$MISE_RUSTUP_HOME/probe\""),
    ])?;
    let ran = run_job(&world, &double_server()?)?;
    ensure!(
        std::fs::symlink_metadata(&rustup)?.is_symlink(),
        "the config hook did not swap the root: {}",
        ran.stdout
    );
    assert_failed(&ran, &link_refusal(&rustup));
    ensure!(
        !world.install_ran(),
        "mise install ran: {:?}",
        world.mise_calls()
    );
    ensure!(
        tree(&outside)?.len() == 1,
        "the outside directory changed: {:?}",
        tree(&outside)?
    );
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn mise_action_confines_mise_writes_on_linux() -> Result<()> {
    let world = unfilled()?;
    let outside = world.outside()?;
    let binary_dir = world.job_binary_dir();
    let home = world.home();
    let hook = format!(
        "mkdir -p \"$MISE_DATA_DIR/installs\"\ntouch \"$MISE_DATA_DIR/installs/allowed\"\nif touch \"$HOME/ok\"; then touch \"$MISE_DATA_DIR/installs/home-allowed\"; fi\nif touch \"$MISE_SYSTEM_CONFIG_DIR/ok\"; then touch \"$MISE_DATA_DIR/installs/system-allowed\"; fi\nif touch \"$MISE_CACHE_DIR/ok\"; then touch \"$MISE_DATA_DIR/installs/cache-allowed\"; fi\nif touch \"$TMPDIR/ok\"; then touch \"$MISE_DATA_DIR/installs/tmp-allowed\"; fi\nif echo x >> \"$MISE_TRUSTED_CONFIG_PATHS/mise.toml\"; then touch \"$MISE_DATA_DIR/installs/config-leaked\"; fi\nln -s '{outside}/escaped' \"$MISE_DATA_DIR/installs/escape\"\nif touch \"$MISE_DATA_DIR/installs/escape\"; then touch \"$MISE_DATA_DIR/installs/leaked\"; fi\nrm -f \"$MISE_DATA_DIR/installs/escape\"\nif touch '{binary}/escape'; then touch \"$MISE_DATA_DIR/installs/binary-leaked\"; fi\nif touch '{home}/escape'; then touch \"$MISE_DATA_DIR/installs/home-leaked\"; fi\n",
        outside = outside.display(),
        binary = binary_dir.display(),
        home = home.display(),
    );
    world.arm_hooks(&[("install", &hook)])?;
    let ran = run_job(&world, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        world.installs().join("allowed").is_file(),
        "the allowed probe was not written"
    );
    for name in [
        "home-allowed",
        "system-allowed",
        "cache-allowed",
        "tmp-allowed",
    ] {
        ensure!(
            world.installs().join(name).is_file(),
            "{name} was not written\n{}",
            ran.stdout
        );
    }
    for name in ["leaked", "binary-leaked", "home-leaked", "config-leaked"] {
        ensure!(
            !world.installs().join(name).exists(),
            "{name} was written\n{}",
            ran.stdout
        );
    }
    ensure!(
        std::fs::read_dir(&outside)?.next().is_none(),
        "the outside directory changed"
    );
    ensure!(
        !binary_dir.join("escape").exists(),
        "the binary directory was written"
    );
    ensure!(!home.join("escape").exists(), "HOME was written");
    Ok(())
}

#[cfg(not(target_os = "linux"))]
#[test]
fn mise_action_does_not_confine_mise_writes_off_linux() -> Result<()> {
    let world = unfilled()?;
    let outside = world.outside()?;
    let hook = format!(": > '{}/legacy'\n", outside.display());
    world.arm_hooks(&[("install", &hook)])?;
    let ran = run_job(&world, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        outside.join("legacy").is_file(),
        "the hook did not write outside on a platform without Landlock"
    );
    Ok(())
}
