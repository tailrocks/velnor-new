// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{fs, path::Path, process::Command};

use tempfile::TempDir;

use super::ControllerLoop;
use crate::{
    config::RepositoryConnection, daemon_lock::DaemonLock,
    host_controller::retirement::removed_fixture, rust_runner::Handover,
};
use fixture::{TestResult, binding, config_text, config_text_for, controller};

#[path = "handover_tests/fixture.rs"]
mod fixture;

const CHILD: &str = "VELNOR_HANDOVER_BOUND_CHILD";
const HELD_LINE: &str = "host controller handover: connection conn-held is not retired yet";

async fn refresh(controller: &mut ControllerLoop<'_>) -> TestResult<Option<Handover>> {
    Ok(controller.refresh_config_and_retire().await?)
}

async fn settled(controller: &mut ControllerLoop<'_>) -> TestResult<bool> {
    Ok(matches!(
        refresh(controller).await?,
        Some(Handover::RustRunner)
    ))
}

async fn switch_to_rust_runner(
    dir: &TempDir,
    controller: &mut ControllerLoop<'_>,
    connection_id: &str,
) -> TestResult<()> {
    fixture::switch_to_rust_runner(dir, connection_id)?;
    assert!(
        refresh(controller).await?.is_none(),
        "the reload that selects rust-runner only starts the drain"
    );
    Ok(())
}

fn drain_proof_without_the_drained_record(state: &Path, binding: &RepositoryConnection) {
    removed_fixture(state, binding);
    let drained = state
        .join("connection-drain")
        .join(format!("{}~drained", binding.connection_id.as_str()));
    fs::remove_file(drained).expect("drained proof");
}

#[tokio::test]
async fn a_launch_mode_handover_hands_over_at_once_and_keeps_a_configured_connection_active()
-> TestResult<()> {
    let dir = tempfile::tempdir()?;
    let kept = binding("conn-kept")?;
    let lock = DaemonLock::try_acquire_daemon(&fixture::state_path(&dir)?)?;
    let mut controller = controller(&dir, &lock, &config_text("conn-kept")).await?;
    controller.journal.connection_scope(&kept).await?;

    switch_to_rust_runner(&dir, &mut controller, "conn-kept").await?;

    assert!(
        settled(&mut controller).await?,
        "a connection that host.toml still lists must not hold the handover"
    );
    assert!(
        !controller.journal.is_retired_and_drained(&kept).await?,
        "a mode switch must not retire a connection the next launch mode still serves"
    );
    Ok(())
}

#[tokio::test]
async fn a_handover_retires_a_removed_connection_before_it_goes_ahead() -> TestResult<()> {
    let dir = tempfile::tempdir()?;
    let removed = binding("conn-removed")?;
    let lock = DaemonLock::try_acquire_daemon(&fixture::state_path(&dir)?)?;
    let mut controller = controller(&dir, &lock, &config_text("conn-kept")).await?;
    controller.journal.connection_scope(&removed).await?;
    removed_fixture(&controller.state, &removed);
    controller.pending_retirements.push(removed.clone());

    switch_to_rust_runner(&dir, &mut controller, "conn-kept").await?;

    assert!(settled(&mut controller).await?);
    assert!(
        controller.journal.is_retired_and_drained(&removed).await?,
        "the removed connection must be retired in the journal before the handover"
    );
    assert_eq!(
        controller.pending_retirements,
        Vec::<RepositoryConnection>::new()
    );
    Ok(())
}

#[tokio::test]
async fn a_handover_waits_for_a_running_session_and_goes_ahead_once_it_is_gone() -> TestResult<()> {
    let dir = tempfile::tempdir()?;
    let kept = binding("conn-kept")?;
    let lock = DaemonLock::try_acquire_daemon(&fixture::state_path(&dir)?)?;
    let mut controller = controller(&dir, &lock, &config_text("conn-kept")).await?;
    let session = fixture::session(&controller, &kept).await?;
    controller.connection_sessions.push(session);

    switch_to_rust_runner(&dir, &mut controller, "conn-kept").await?;

    assert!(
        !settled(&mut controller).await?,
        "the handover must not start while a session is still running"
    );
    controller.connection_sessions.clear();
    assert!(
        settled(&mut controller).await?,
        "the handover must go ahead once the sessions are gone"
    );
    Ok(())
}

#[test]
fn the_handover_is_bounded_to_twenty_iterations() {
    assert_eq!(
        super::super::transitions::HANDOVER_RETIREMENT_ATTEMPTS,
        20,
        "issue #3051: a retirement that cannot finish holds the handover for about 20 iterations"
    );
}

fn held_in_child(test: &str) -> TestResult<()> {
    let name = format!("{}::{test}", module_path!());
    let (_, name) = name.split_once("::").ok_or("test module")?;
    let output = Command::new(std::env::current_exe()?)
        .args(["--exact", name, "--nocapture"])
        .env(CHILD, "1")
        .output()?;
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        output.status.success(),
        "{}\n{stderr}",
        String::from_utf8_lossy(&output.stdout)
    );
    assert!(
        stderr.lines().any(|line| line == HELD_LINE),
        "the held connection was not named:\n{stderr}"
    );
    Ok(())
}

fn block_on_in_child(held: impl Future<Output = TestResult<()>>) -> TestResult<()> {
    tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?
        .block_on(held)
}

#[test]
fn a_handover_goes_ahead_after_the_bound_and_names_the_held_connection() -> TestResult<()> {
    if std::env::var_os(CHILD).is_some() {
        return block_on_in_child(held_connection(false));
    }
    held_in_child("a_handover_goes_ahead_after_the_bound_and_names_the_held_connection")
}

#[test]
fn a_connection_removed_by_the_same_edit_stays_pending_and_is_bounded() -> TestResult<()> {
    if std::env::var_os(CHILD).is_some() {
        return block_on_in_child(held_connection(true));
    }
    held_in_child("a_connection_removed_by_the_same_edit_stays_pending_and_is_bounded")
}

async fn held_connection(removed_by_the_switch: bool) -> TestResult<()> {
    let dir = tempfile::tempdir()?;
    let held = binding("conn-held")?;
    let lock = DaemonLock::try_acquire_daemon(&fixture::state_path(&dir)?)?;
    let listed: &[&str] = if removed_by_the_switch {
        &["conn-kept", "conn-held"]
    } else {
        &["conn-kept"]
    };
    let mut controller = controller(&dir, &lock, &config_text_for(listed)).await?;
    controller.journal.connection_scope(&held).await?;
    drain_proof_without_the_drained_record(&controller.state, &held);
    if !removed_by_the_switch {
        controller.pending_retirements.push(held.clone());
    }

    switch_to_rust_runner(&dir, &mut controller, "conn-kept").await?;

    for call in 1..super::super::transitions::HANDOVER_RETIREMENT_ATTEMPTS {
        assert!(
            !settled(&mut controller).await?,
            "call {call} went ahead before the bound"
        );
    }
    assert!(settled(&mut controller).await?);
    assert_eq!(controller.pending_retirements, vec![held]);
    Ok(())
}
