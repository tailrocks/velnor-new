// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::process::Command;

use serde_json::{Value, json};
use velnor_ci::report::{LaneMetrics, check};

const BUILD: &[&str] = &[
    "cargo-nextest",
    "nextest",
    "archive",
    "--workspace",
    "--locked",
];

fn unit() -> Value {
    json!({
        "package_id": "path+file:///checkout/crates/velnor-workflows#velnor_workflows@0.0.0",
        "manifest_path": "checkout/crates/velnor-workflows/Cargo.toml",
        "target": {"name": "velnor_workflows", "kind": ["lib"], "crate_types": ["lib"], "src_path": "checkout/crates/velnor-workflows/src/lib.rs"},
        "profile": {"opt_level": "0", "debuginfo": 2, "debug_assertions": true, "overflow_checks": true, "test": false},
        "features": ["default"],
        "filenames": ["target/debug/deps/libvelnor_workflows-0123abcd.rlib"],
        "fresh": false
    })
}

fn lane(name: &str, machine: Option<&str>, builds: usize) -> LaneMetrics {
    let mut value = super::report::lane();
    value["lane"] = json!(name);
    value["caches"] = json!([]);
    value["machine"] = json!(machine);
    let template = value["invocations"][0].clone();
    value["invocations"] = (0..builds)
        .map(|_| {
            let mut invocation = template.clone();
            invocation["argv"] = json!(BUILD);
            invocation["compilations"] = json!([]);
            invocation["artifacts"] = json!([unit()]);
            invocation
        })
        .collect();
    super::report::metrics(value)
}

fn failure(lanes: &[LaneMetrics]) -> String {
    check(lanes)
        .err()
        .map_or_else(String::new, |error| error.to_string())
}

const REPEAT: &str = "velnor_workflows: identical observed compilation unit executed 2 times";

#[test]
fn apart_machine_builds_the_unit_again_without_waste() {
    let lanes = [
        lane("rust-root", None, 1),
        lane("rust-lane-slow", Some("apart-runner"), 1),
    ];
    let result = check(&lanes);
    assert!(result.is_ok(), "{result:?}");
}

#[test]
fn apart_machine_does_not_excuse_two_builds_in_the_root_job() {
    let lanes = [
        lane("rust-root", None, 2),
        lane("rust-lane-slow", Some("apart-runner"), 1),
    ];
    let message = failure(&lanes);
    assert!(message.contains(REPEAT), "{message}");
}

#[test]
fn apart_machine_is_absent_for_a_lane_that_does_not_run_apart() {
    let lanes = [lane("rust-root", None, 1), lane("rust-lane-slow", None, 1)];
    let message = failure(&lanes);
    assert!(message.contains(REPEAT), "{message}");
}

#[test]
fn apart_machine_shared_by_two_lanes_is_still_one_machine() {
    let lanes = [
        lane("rust-lane-a", Some("apart-runner"), 1),
        lane("rust-lane-b", Some("apart-runner"), 1),
    ];
    let message = failure(&lanes);
    assert!(message.contains(REPEAT), "{message}");
}

fn reported_machine(
    name: &str,
    machine: Option<&str>,
) -> Result<Option<String>, Box<dyn std::error::Error>> {
    let repo = crate::io::Repo::empty(name);
    let mut command = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    match machine {
        Some(machine) => command.env("VELNOR_REPORT_MACHINE", machine),
        None => command.env_remove("VELNOR_REPORT_MACHINE"),
    };
    let output = command
        .arg("report")
        .current_dir(repo.root())
        .env("RUNNER_TEMP", repo.root())
        .env("GITHUB_JOB", "rust-lane-slow")
        .env("VELNOR_REPORT_CACHES", "[]")
        .env("VELNOR_REPORT_STEPS", "{}")
        .env_remove("GITHUB_TOKEN")
        .env_remove("CARGO_TARGET_DIR")
        .output()?;
    assert!(output.status.success(), "{output:?}");
    let metrics: LaneMetrics =
        serde_json::from_slice(&fs::read(repo.root().join("ci-metrics.json"))?)?;
    Ok(metrics.machine)
}

#[test]
fn the_report_command_records_the_machine_its_step_names() -> Result<(), Box<dyn std::error::Error>>
{
    assert_eq!(
        reported_machine("report-machine-apart", Some("apart-runner"))?.as_deref(),
        Some("apart-runner")
    );
    assert_eq!(reported_machine("report-machine-none", None)?, None);
    Ok(())
}
