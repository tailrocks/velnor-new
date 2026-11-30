// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::{fs, path::Path, process::Command};

use super::ControllerLoop;
use crate::{
    config::RepositoryConnection, daemon_lock::DaemonLock,
    host_controller::retirement::removed_fixture, rust_runner::Handover,
};
use fixture::{TestResult, binding, config_text, controller};

#[path = "handover_tests/fixture.rs"]
mod fixture;

const CHILD: &str = "VELNOR_HANDOVER_BOUND_CHILD";
const HELD_LINE: &str = "host controller handover: connection conn-held is not retired yet";

async fn settled(controller: &mut ControllerLoop<'_>) -> TestResult<bool> {
    Ok(matches!(
        controller.refresh_config_and_retire().await?,
        Some(Handover::RustRunner)
    ))
}

async fn scope_is_active(controller: &ControllerLoop<'_>, binding: &RepositoryConnection) -> bool {
    controller.journal.connection_scope(binding).await.is_ok()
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

    fixture::begin(&mut controller).await;

    assert!(controller.handover.is_some());
    assert!(
        settled(&mut controller).await?,
        "a connection that host.toml still lists must not hold the handover"
    );
    assert!(
        scope_is_active(&controller, &kept).await,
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

    fixture::begin(&mut controller).await;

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

#[test]
fn a_handover_goes_ahead_after_the_bound_and_names_the_held_connection() -> TestResult<()> {
    if std::env::var_os(CHILD).is_some() {
        return tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()?
            .block_on(held_connection());
    }
    let name = concat!(
        module_path!(),
        "::a_handover_goes_ahead_after_the_bound_and_names_the_held_connection"
    );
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

async fn held_connection() -> TestResult<()> {
    let dir = tempfile::tempdir()?;
    let held = binding("conn-held")?;
    let lock = DaemonLock::try_acquire_daemon(&fixture::state_path(&dir)?)?;
    let mut controller = controller(&dir, &lock, &config_text("conn-kept")).await?;
    controller.journal.connection_scope(&held).await?;
    drain_proof_without_the_drained_record(&controller.state, &held);
    controller.pending_retirements.push(held.clone());

    fixture::begin(&mut controller).await;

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
