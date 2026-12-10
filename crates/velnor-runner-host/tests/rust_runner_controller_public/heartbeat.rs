// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::json;
use velnor_runner_host::{
    HeldReport, Readiness, controller_held, controller_readiness, doctor_json, status_json,
};

use super::fixtures::{TestResult, hex_sha256};
use super::harness::World;

const STALE_MS: u64 = 31_000;
const STATUS_HELD: &str = concat!(
    r#"{"state":"reconciling","version":"1.2.3","held":{"connection":"conn-test-1","step":"set","#,
    r#""reason":"registration rejected"}}"#
);
const DOCTOR_HELD: &str = concat!(
    r#"{"state":"reconciling","probe":false,"held":{"connection":"conn-test-1","step":"set","#,
    r#""reason":"registration rejected"}}"#
);

fn beat_at(world: &World, hash: &str, phase: &str, offset_ms: i64) -> TestResult<()> {
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
    std::fs::write(
        world.state.join("rust-runner-controller.json"),
        json!({"config_sha256": hash, "phase": phase, "updated_unix_ms": now + offset_ms})
            .to_string(),
    )?;
    Ok(())
}

fn beat(world: &World, hash: &str, phase: &str, age_ms: u64) -> TestResult<()> {
    beat_at(world, hash, phase, -i64::try_from(age_ms)?)
}

pub(super) fn run() -> TestResult<()> {
    let world = World::new("T11", 1, true)?;
    let hash = hex_sha256(&std::fs::read(world.state.join("host.toml"))?);
    for (phase, fresh) in [
        ("ready", Readiness::Ready),
        ("startup", Readiness::Reconciling),
        ("waiting_for_credentials", Readiness::WaitingForCredentials),
    ] {
        beat(&world, &hash, phase, 0)?;
        assert_eq!(
            controller_readiness(&world.state),
            fresh,
            "a fresh {phase} heartbeat"
        );
        beat(&world, &hash, phase, STALE_MS)?;
        assert_eq!(
            controller_readiness(&world.state),
            Readiness::Degraded,
            "a {phase} heartbeat older than 30 s must read as Degraded"
        );
    }
    beat_at(&world, &hash, "ready", 3_600_000)?;
    assert_eq!(
        controller_readiness(&world.state),
        Readiness::Degraded,
        "a heartbeat stamped in the future must read as Degraded"
    );
    Ok(())
}

pub(super) fn held_report_and_json_shapes() -> TestResult<()> {
    let world = World::new("T11-held", 1, true)?;
    let hash = hex_sha256(&std::fs::read(world.state.join("host.toml"))?);
    let held = json!({"connection":"conn-test-1","step":"set","reason":"registration rejected"});
    beat_with_held(&world, &hash, "startup", &held, 0)?;
    assert_eq!(
        controller_held(&world.state),
        Some(HeldReport {
            connection: Some("conn-test-1".to_owned()),
            step: "set".to_owned(),
            reason: "registration rejected".to_owned(),
        })
    );
    let report = controller_held(&world.state)
        .ok_or_else(|| std::io::Error::other("fresh held report missing"))?;
    assert_eq!(
        status_json(Readiness::Reconciling, "1.2.3", Some(&report)),
        STATUS_HELD
    );
    assert_eq!(
        doctor_json(Readiness::Reconciling, false, Some(&report)),
        DOCTOR_HELD
    );
    assert_eq!(
        status_json(Readiness::Ready, "1.2.3", None),
        r#"{"state":"ready","version":"1.2.3"}"#
    );
    assert_eq!(
        doctor_json(Readiness::Ready, false, None),
        r#"{"state":"ready","probe":false}"#
    );
    beat_with_held(&world, &hash, "startup", &held, -i64::try_from(STALE_MS)?)?;
    assert_eq!(controller_held(&world.state), None);
    beat_with_held(&world, &hash, "ready", &held, 0)?;
    assert_eq!(controller_held(&world.state), None);
    Ok(())
}

fn beat_with_held(
    world: &World,
    hash: &str,
    phase: &str,
    held: &serde_json::Value,
    offset_ms: i64,
) -> TestResult<()> {
    let now = i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis())?;
    std::fs::write(
        world.state.join("rust-runner-controller.json"),
        json!({"config_sha256":hash,"phase":phase,"updated_unix_ms":now + offset_ms,"held":held})
            .to_string(),
    )?;
    Ok(())
}
