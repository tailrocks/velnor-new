// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use nix::sys::signal::{Signal, kill};
use nix::unistd::Pid;

use super::*;

fn deletes(api: &Api) -> usize {
    api.requests.lock().map_or(0, |seen| {
        seen.iter()
            .filter(|line| line.starts_with("delete /installation/token"))
            .count()
    })
}

fn wait_until(what: &str, ready: impl Fn() -> bool) -> TestResult {
    let deadline = Instant::now() + Duration::from_secs(30);
    while !ready() {
        if Instant::now() > deadline {
            return Err(format!("timed out waiting for {what}").into());
        }
        thread::sleep(Duration::from_millis(20));
    }
    Ok(())
}

#[test]
fn a_cancellation_during_the_fetch_revokes_the_token_before_the_process_exits() -> TestResult {
    for signal in [Signal::SIGTERM, Signal::SIGINT] {
        let fixture = Fixture::new("fetch-cancel", 0)?;
        let root = fs::canonicalize(fixture.repo.root())?;
        script(
            &root.join("trusted/bin/cargo"),
            &format!("echo started > {}/log/started\nsleep 20", root.display()),
        )?;
        let api = serve(204)?;
        let mut command = fixture.command(
            &api,
            Some(TOKEN),
            None,
            &["--manifest-path", "Cargo.toml"],
            &[],
        );
        let mut child = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        wait_until("the fetch to start cargo", || {
            !fixture.log("started").is_empty()
        })?;
        assert_eq!(
            deletes(&api),
            0,
            "the token was revoked before the cancellation"
        );
        kill(Pid::from_raw(i32::try_from(child.id())?), signal)?;
        let status = child.wait()?;
        assert!(!status.success(), "{signal}: {status:?}");
        assert_eq!(
            deletes(&api),
            1,
            "{signal}: the cancelled fetch left the token live"
        );
    }
    Ok(())
}

#[test]
fn an_unset_api_url_still_tries_to_revoke_on_the_api_the_runner_names() -> TestResult {
    let fixture = Fixture::new("fetch-unset-api", 0)?;
    let api = serve(204)?;
    let mut command = fixture.command(
        &api,
        Some(TOKEN),
        None,
        &["--manifest-path", "Cargo.toml"],
        &[],
    );
    command
        .env_remove("VELNOR_API_URL")
        .env("GITHUB_API_URL", &api.url);
    let output = command.output()?;
    assert!(!output.status.success(), "{output:?}");
    assert_eq!(fixture.log("cargo.args"), "");
    assert_eq!(deletes(&api), 1);
    Ok(())
}

#[test]
fn revoking_a_token_that_is_already_revoked_succeeds() -> TestResult {
    let api = serve(401)?;
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .env_clear()
        .arg("revoke-token")
        .env("VELNOR_APP_TOKEN", TOKEN)
        .env("VELNOR_API_URL", &api.url)
        .output()?;
    assert!(output.status.success(), "{output:?}");
    assert_eq!(deletes(&api), 1);
    let api = serve(500)?;
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .env_clear()
        .arg("revoke-token")
        .env("VELNOR_APP_TOKEN", TOKEN)
        .env("VELNOR_API_URL", &api.url)
        .output()?;
    assert!(!output.status.success(), "{output:?}");
    Ok(())
}

#[test]
fn a_cancellation_during_the_final_delete_waits_for_the_delete_to_return() -> TestResult {
    let delay = Duration::from_millis(1500);
    let fixture = Fixture::new("fetch-cancel-delete", 0)?;
    let api = serve_after(204, "", delay)?;
    let mut command = fixture.command(
        &api,
        Some(TOKEN),
        None,
        &["--manifest-path", "Cargo.toml"],
        &[],
    );
    let mut child = command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    wait_until("the final delete to reach the API", || deletes(&api) == 1)?;
    let sent = Instant::now();
    kill(Pid::from_raw(i32::try_from(child.id())?), Signal::SIGTERM)?;
    child.wait()?;
    assert!(
        sent.elapsed() >= delay.saturating_sub(Duration::from_millis(500)),
        "the process exited {:?} after the signal, while the delete was still in flight",
        sent.elapsed()
    );
    assert_eq!(deletes(&api), 1);
    Ok(())
}
