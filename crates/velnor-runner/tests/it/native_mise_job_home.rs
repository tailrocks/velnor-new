// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::os::unix::fs::PermissionsExt;
use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail, ensure};

use crate::mise_job_home::{double_bytes, double_digest, request_line, tree, unfilled};
use crate::mise_server::{Reply, Server};
use crate::mise_world::{VERSION, World, assert_failed, job_fixture};

const CARGO_HOME_SCRIPT: &str = "echo \"cargo_home=${CARGO_HOME-unset}\"";
const HOME_REFUSED: &str =
    "mise policy: HOME is not an absolute directory; tools cannot be installed into this job";

fn installed_line(world: &World) -> String {
    format!(
        "velnor: tools {} not in the host store; installed into this job",
        world.tools_key()
    )
}

fn double_server() -> Result<Server> {
    Server::serve(Reply::Body(double_bytes()?))
}

#[test]
fn mise_action_installs_into_the_job_home_when_the_key_is_not_in_the_store() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[("CARGO_HOME_FROM_ENV", "1")])?;
    let server = double_server()?;
    let elsewhere = world.root.join("elsewhere");
    std::fs::create_dir_all(&elsewhere)?;
    let job = world.with_final_script(&job_fixture("mise_action_ok"), CARGO_HOME_SCRIPT)?;
    let job = world.with_input(&job, "sha256", &double_digest()?.to_uppercase())?;
    let job = world.with_job_env(&job, &[("HOME", &elsewhere.to_string_lossy())])?;
    let tools = world.store.join("tools");
    let ran = world.run_downloading(&job, &server)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(ran.has_line(&installed_line(&world)), "{}", ran.stdout);
    ensure!(ran.has_line("cargo_home=unset"), "{}", ran.stdout);
    ensure!(
        server.requests() == vec![request_line()],
        "{:?}",
        server.requests()
    );
    ensure!(
        world.mise_installs() == vec!["argv=install --locked"],
        "{:?}",
        world.mise_calls()
    );
    let data = world.home().join(".local/share/mise");
    for call in world.calls() {
        ensure!(
            call.env_value("MISE_DATA_DIR") == data.display().to_string(),
            "{}: {}",
            call.argv,
            call.env_value("MISE_DATA_DIR")
        );
    }
    let mode = std::fs::metadata(world.job_binary())?.permissions().mode() & 0o777;
    ensure!(mode == 0o755, "the binary mode is {mode:o}");
    let left = tree(&tools)?;
    ensure!(
        left.len() == 1,
        "the job wrote into the tools store: {left:?}"
    );
    Ok(())
}

#[test]
fn mise_action_passes_install_args_to_the_job_install() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let job = world.only_first_step(&job_fixture("mise_action_install_args"))?;
    let ran = world.run_downloading(&job, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(
        world.mise_installs() == vec!["argv=install --locked jactionlint shellcheck node"],
        "{:?}",
        world.mise_calls()
    );
    Ok(())
}

#[test]
fn mise_action_refuses_a_download_that_does_not_match_the_pinned_digest() -> Result<()> {
    let world = unfilled()?;
    let server = double_server()?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let ran = world.run_with_pinned_digest(&job, &server)?;
    assert_failed(&ran, &format!("mise {VERSION} sha256 mismatch"));
    ensure!(world.calls().is_empty(), "{:?}", world.mise_calls());
    ensure!(!world.job_binary().exists(), "the binary was installed");
    ensure!(
        world.job_home_leftovers().is_empty(),
        "{:?}",
        world.job_home_leftovers()
    );
    Ok(())
}

#[test]
fn mise_action_never_runs_a_planted_binary_when_the_download_is_wrong() -> Result<()> {
    let world = unfilled()?;
    let marker = world.root.join("planted-ran");
    std::fs::create_dir_all(world.job_binary_dir())?;
    std::fs::write(
        world.job_binary(),
        format!("#!/bin/sh\ntouch {}\n", marker.display()),
    )?;
    std::fs::set_permissions(world.job_binary(), std::fs::Permissions::from_mode(0o755))?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let ran = world.run_with_pinned_digest(&job, &double_server()?)?;
    assert_failed(&ran, &format!("mise {VERSION} sha256 mismatch"));
    ensure!(!marker.exists(), "the planted binary ran");
    Ok(())
}

#[test]
fn mise_action_refuses_a_sha256_input_that_differs_from_the_pinned_digest() -> Result<()> {
    let world = unfilled()?;
    let server = double_server()?;
    let job = world.with_input(
        &world.only_first_step(&job_fixture("mise_action_ok"))?,
        "sha256",
        &"0".repeat(64),
    )?;
    let ran = world.run_with_pinned_digest(&job, &server)?;
    assert_failed(
        &ran,
        &format!("mise {VERSION} sha256 input does not match the pinned digest"),
    );
    ensure!(server.requests().is_empty(), "{:?}", server.requests());
    ensure!(!world.job_binary().exists(), "the binary was installed");
    for home in [".cargo", ".rustup", ".local/share/mise"] {
        ensure!(
            !world.home().join(home).exists(),
            "{home} was created before the refusal"
        );
    }
    Ok(())
}

#[test]
fn mise_action_keeps_what_an_existing_home_already_holds() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let markers = [".cargo/registry/marker", ".rustup/marker"];
    for marker in markers {
        let path = world.home().join(marker);
        std::fs::create_dir_all(path.parent().context("a marker needs a parent")?)?;
        std::fs::write(&path, "kept")?;
    }
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let ran = world.run_downloading(&job, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    for marker in markers {
        let kept = std::fs::read_to_string(world.home().join(marker));
        ensure!(kept.as_deref().ok() == Some("kept"), "{marker}: {kept:?}");
    }
    Ok(())
}

#[test]
fn mise_action_reports_a_failed_install_in_the_job_home() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[("INSTALL_EXIT", "1")])?;
    let job = world.only_first_step(&job_fixture("mise_action_missing_tool"))?;
    let ran = world.run_downloading(&job, &double_server()?)?;
    ensure!(
        ran.has_line("mise ERROR: tool is missing"),
        "{}",
        ran.stdout
    );
    assert_failed(
        &ran,
        "mise install --locked failed; see the mise output above",
    );
    let calls = world.mise_calls();
    ensure!(world.mise_installs().len() == 1, "{calls:?}");
    ensure!(
        !calls.iter().any(|call| call.starts_with("argv=env")),
        "{calls:?}"
    );
    Ok(())
}

#[test]
fn mise_action_refuses_a_home_that_is_not_an_absolute_directory() -> Result<()> {
    let world = unfilled()?;
    let file = world.root.join("home-is-a-file");
    std::fs::write(&file, "")?;
    let server = double_server()?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    for home in [".", &file.to_string_lossy()] {
        let digest = double_digest()?;
        let ran = world.run(
            &job,
            &[
                ("HOME", home),
                (crate::mise_job_home::BASE_URL, &server.base()),
                (crate::mise_job_home::DIGEST, &digest),
            ],
        )?;
        assert_failed(&ran, HOME_REFUSED);
    }
    ensure!(server.requests().is_empty(), "{:?}", server.requests());
    Ok(())
}

#[test]
fn mise_action_cancelled_during_the_download_installs_nothing() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    let server = Server::serve(Reply::Stall {
        announced: 1 << 20,
        partial: vec![0; 4096],
    })?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let runner = world.start_downloading(&job, &server)?;
    let deadline = Instant::now() + Duration::from_secs(20);
    let started = |world: &World| {
        std::fs::read_dir(world.job_binary_dir()).is_ok_and(|entries| {
            entries.filter_map(Result::ok).any(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".mise-download-")
                    && entry.metadata().is_ok_and(|meta| meta.len() > 0)
            })
        })
    };
    while !started(&world) {
        if Instant::now() > deadline {
            bail!("the download never started");
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let signalled = Command::new("kill")
        .args(["-TERM", &runner.id().to_string()])
        .status()
        .context("run kill")?;
    ensure!(signalled.success(), "kill failed");
    let output = runner
        .wait_with_output()
        .context("wait for velnor-runner")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    ensure!(!stdout.contains("job succeeded"), "{stdout}");
    ensure!(stdout.contains("cancelled"), "{stdout}");
    ensure!(
        world.job_home_leftovers().is_empty(),
        "{:?}",
        world.job_home_leftovers()
    );
    ensure!(world.calls().is_empty(), "{:?}", world.mise_calls());
    ensure!(!world.job_binary().exists(), "the binary was installed");
    Ok(())
}

#[test]
fn mise_action_installs_into_the_job_home_when_the_key_directory_has_no_ready_file() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    for name in ["data", "rustup", "cargo"] {
        std::fs::create_dir_all(world.tools_dir().join(name))?;
    }
    world.seal_store()?;
    let tools = world.store.join("tools");
    let before = tree(&tools)?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let ran = world.run_downloading(&job, &double_server()?)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(ran.has_line(&installed_line(&world)), "{}", ran.stdout);
    ensure!(
        world.mise_installs() == vec!["argv=install --locked"],
        "{:?}",
        world.mise_calls()
    );
    ensure!(world.job_binary().is_file(), "the binary was not installed");
    ensure!(tree(&tools)? == before, "the job changed the tools store");
    Ok(())
}

#[test]
fn mise_action_fails_the_step_on_an_http_error_and_leaves_nothing() -> Result<()> {
    for status in [404, 503] {
        let world = unfilled()?;
        let server = Server::serve(Reply::Status(status))?;
        let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
        let ran = world.run_downloading(&job, &server)?;
        ensure!(
            ran.stdout
                .lines()
                .any(|line| line.starts_with(&format!("mise {VERSION} download failed")))
                && ran.has_line("step 1 failed")
                && ran.has_line("job failed"),
            "{status}: {}",
            ran.stdout
        );
        ensure!(ran.code == Some(1), "{status}: {:?}", ran.code);
        ensure!(
            server.requests() == vec![request_line()],
            "{:?}",
            server.requests()
        );
        ensure!(world.calls().is_empty(), "{:?}", world.mise_calls());
        ensure!(!world.job_binary().exists(), "the binary was installed");
        ensure!(
            world.job_home_leftovers().is_empty(),
            "{status}: {:?}",
            world.job_home_leftovers()
        );
    }
    Ok(())
}

#[test]
fn mise_action_installs_into_the_job_home_when_the_ready_store_lacks_the_binary() -> Result<()> {
    let world = unfilled()?;
    world.configure_job_double(&[])?;
    std::fs::create_dir_all(world.tools_dir())?;
    std::fs::write(world.ready_file(), "")?;
    let server = double_server()?;
    let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
    let ran = world.run_downloading(&job, &server)?;
    ensure!(ran.has_line("job succeeded"), "{}", ran.stdout);
    ensure!(ran.has_line(&installed_line(&world)), "{}", ran.stdout);
    ensure!(
        server.requests() == vec![request_line()],
        "{:?}",
        server.requests()
    );
    ensure!(
        world.job_binary().is_file(),
        "the job binary was not installed"
    );
    Ok(())
}

#[test]
fn mise_action_refuses_a_link_at_a_home_leaf_and_writes_nothing_through_it() -> Result<()> {
    for link in [".cargo", ".rustup", ".local/share/mise"] {
        let world = unfilled()?;
        world.configure_job_double(&[])?;
        let outside = world.root.join("outside");
        std::fs::create_dir_all(&outside)?;
        let at = world.home().join(link);
        std::fs::create_dir_all(at.parent().context("a link needs a parent")?)?;
        std::os::unix::fs::symlink(&outside, &at)?;
        let server = double_server()?;
        let job = world.only_first_step(&job_fixture("mise_action_ok"))?;
        let ran = world.run_downloading(&job, &server)?;
        let refusal = format!(
            "mise policy: {} is a link or not a directory; refusing to install through it",
            world.home().join(link).display()
        );
        assert_failed(&ran, &refusal);
        ensure!(
            std::fs::read_dir(&outside)?.next().is_none(),
            "{link}: the step wrote through the link: {:?}",
            tree(&outside)?
        );
        ensure!(
            server.requests().is_empty(),
            "{link}: {:?}",
            server.requests()
        );
    }
    Ok(())
}
