// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

#[path = "rust_runner_public/config_options.rs"]
mod config_options;
#[path = "rust_runner_public/hardening.rs"]
mod hardening;
#[path = "rust_runner_public/hostile.rs"]
mod hostile;
#[path = "rust_runner_public/inside.rs"]
mod inside;
#[path = "rust_runner_public/job_runtime.rs"]
mod job_runtime;
#[path = "rust_runner_public/jobs.rs"]
mod jobs;
#[path = "rust_runner_public/launch.rs"]
mod launch;
#[path = "rust_runner_public/layout.rs"]
mod layout;
#[path = "rust_runner_public/machine.rs"]
mod machine;
#[path = "rust_runner_public/migration.rs"]
mod migration;
#[path = "rust_runner_public/orb_calls.rs"]
mod orb_calls;
#[path = "rust_runner_public/orb_trust.rs"]
mod orb_trust;
#[path = "rust_runner_public/refresh_race.rs"]
mod refresh_race;
#[path = "rust_runner_public/removal.rs"]
mod removal;
#[path = "rust_runner_public/runner_copy.rs"]
mod runner_copy;
#[path = "rust_runner_public/runner_snapshot.rs"]
mod runner_snapshot;
#[path = "rust_runner_public/state_fifo.rs"]
mod state_fifo;
#[path = "rust_runner_public/store.rs"]
mod store;
#[path = "rust_runner_public/support.rs"]
mod support;
#[path = "rust_runner_public/user.rs"]
mod user;

use std::error::Error;
use std::fmt::Write;

use velnor_runner_host::{HostConfig, HostError, LaunchMode, RustRunnerFailure};

use config_options::{MAC_LABELS, host_config};
use support::Fixture;

#[test]
fn rust_runner_fails_when_binary_missing() -> Result<(), Box<dyn Error>> {
    let fixture = Fixture::ready()?;
    std::fs::remove_file(fixture.root.join("host-runner"))?;
    let error = fixture
        .launcher()
        .ensure_machine()
        .err()
        .ok_or("ensure_machine accepted a missing binary")?;
    assert_eq!(
        error,
        HostError::RustRunner(RustRunnerFailure::BinaryMissing)
    );
    assert_eq!(
        error.to_string(),
        "velnor-runner is missing from the host runner path"
    );
    Ok(())
}

#[test]
fn launch_mode_defaults_to_official_runner() -> Result<(), HostError> {
    let parsed = HostConfig::parse(&host_config(
        None,
        "linux/amd64",
        "ubuntu-26.04-scale-set",
        &["velnor", "ubuntu-26.04-scale-set"],
    ))?;
    assert_eq!(parsed.host.launch_mode, LaunchMode::OfficialRunner);
    assert!(
        parsed
            .to_toml()?
            .contains("launch_mode = \"official-runner\"")
    );
    Ok(())
}

#[test]
fn launch_mode_rust_runner_parses() -> Result<(), HostError> {
    let text = host_config(
        Some("rust-runner"),
        "linux/arm64",
        "velnor-mac",
        &MAC_LABELS,
    );
    let parsed = HostConfig::parse_draft(&text)?;
    assert_eq!(parsed.host.launch_mode, LaunchMode::RustRunner);
    assert_eq!(parsed.to_toml().err(), Some(HostError::Config));
    assert_eq!(HostConfig::parse(&text).err(), Some(HostError::Config));
    Ok(())
}

#[test]
fn launch_mode_unknown_value_is_rejected() {
    for mode in ["docker", "rust_runner", "Rust-Runner", ""] {
        assert_eq!(
            HostConfig::parse(&host_config(
                Some(mode),
                "linux/arm64",
                "velnor-mac",
                &MAC_LABELS
            ))
            .err(),
            Some(HostError::Config),
            "{mode}"
        );
    }
}

#[test]
fn rust_runner_mode_accepts_velnor_mac_selector_and_requires_arm64() {
    assert!(
        HostConfig::parse_draft(&host_config(
            Some("rust-runner"),
            "linux/arm64",
            "velnor-mac",
            &MAC_LABELS
        ))
        .is_ok()
    );
    assert_eq!(
        HostConfig::parse_draft(&host_config(
            Some("rust-runner"),
            "linux/amd64",
            "velnor-mac",
            &MAC_LABELS
        ))
        .err(),
        Some(HostError::Config)
    );
    assert_eq!(
        HostConfig::parse(&host_config(
            Some("official-runner"),
            "linux/arm64",
            "velnor-mac",
            &MAC_LABELS
        ))
        .err(),
        Some(HostError::PlatformSelector)
    );
}

#[test]
fn rust_runner_bounds_the_output_it_captures_from_orb() -> Result<(), Box<dyn Error>> {
    removal::orb_output_over_the_capture_bound()
}

#[test]
fn rust_runner_allows_one_controller_per_host_store() -> Result<(), Box<dyn Error>> {
    removal::one_controller_per_host_store()
}

#[test]
fn rust_runner_ignores_a_host_store_override_in_the_environment() -> Result<(), Box<dyn Error>> {
    removal::ignores_a_store_override_in_the_environment(
        "rust_runner_ignores_a_host_store_override_in_the_environment",
    )
}

fn with_machine_disk(lines: &str) -> String {
    host_config(
        Some("rust-runner"),
        "linux/arm64",
        "velnor-mac",
        &MAC_LABELS,
    )
    .replace(
        "[docker]",
        &format!("[host.machine_disk]\n{lines}\n[docker]"),
    )
}

#[test]
fn rust_runner_machine_cap_is_the_store_budget_plus_the_job_allowance_per_job()
-> Result<(), Box<dyn Error>> {
    let default = HostConfig::parse_draft(&host_config(
        Some("rust-runner"),
        "linux/arm64",
        "velnor-mac",
        &MAC_LABELS,
    ))?;
    assert_eq!(default.host.machine_disk_cap_gib(), Some(172));
    let sized = HostConfig::parse_draft(&with_machine_disk(
        "store_budget_gib = 10\njob_limit_gib = 20\njob_slack_gib = 5",
    ))?;
    assert_eq!(sized.host.machine_disk_cap_gib(), Some(35));
    let largest = HostConfig::parse_draft(&with_machine_disk(
        "store_budget_gib = 0\njob_limit_gib = 4096\njob_slack_gib = 0",
    ))?;
    assert_eq!(largest.host.machine_disk_cap_gib(), Some(4096));
    let jobs =
        |count: u32| {
            with_machine_disk("store_budget_gib = 0\njob_limit_gib = 1\njob_slack_gib = 0")
                .replacen("max_jobs = 1\n", &format!("max_jobs = {count}\n"), 1)
        };
    assert_eq!(
        HostConfig::parse_draft(&jobs(1024))?
            .host
            .machine_disk_cap_gib(),
        Some(1024)
    );
    assert_eq!(
        HostConfig::parse_draft(&jobs(1025)).err(),
        Some(HostError::Config)
    );
    for invalid in [
        "job_limit_gib = 0",
        "store_budget_gib = 0\njob_limit_gib = 4097\njob_slack_gib = 0",
        "store_budget_gib = 18446744073709551615",
        "job_slack_gib = 18446744073709551615",
        "store_budget_gib = 20000",
        "unknown_gib = 1",
    ] {
        assert_eq!(
            HostConfig::parse_draft(&with_machine_disk(invalid)).err(),
            Some(HostError::Config),
            "{invalid}"
        );
    }
    Ok(())
}

#[test]
fn the_machine_disk_survives_a_host_toml_round_trip() -> Result<(), HostError> {
    let official = host_config(
        None,
        "linux/amd64",
        "ubuntu-26.04-scale-set",
        &["velnor", "ubuntu-26.04-scale-set"],
    );
    let plain = HostConfig::parse(&official)?.to_toml()?;
    assert!(!plain.contains("machine_disk"), "{plain}");
    let sized = official.replace(
        "[docker]",
        "[host.machine_disk]\nstore_budget_gib = 10\njob_limit_gib = 20\njob_slack_gib = 5\n[docker]",
    );
    let written = HostConfig::parse(&sized)?.to_toml()?;
    assert_eq!(
        HostConfig::parse(&written)?.host.machine_disk_cap_gib(),
        Some(35)
    );
    Ok(())
}

#[test]
fn official_runner_mode_ignores_a_machine_disk_it_never_uses() -> Result<(), HostError> {
    let official = host_config(
        None,
        "linux/amd64",
        "ubuntu-26.04-scale-set",
        &["velnor", "ubuntu-26.04-scale-set"],
    );
    for unused in [
        "job_limit_gib = 0",
        "store_budget_gib = 20000",
        "job_slack_gib = 18446744073709551615",
    ] {
        let text = official.replace(
            "[docker]",
            &format!("[host.machine_disk]\n{unused}\n[docker]"),
        );
        HostConfig::parse(&text)?;
        let rust = text.replace("[host]\n", "[host]\nlaunch_mode = \"rust-runner\"\n");
        assert_eq!(
            HostConfig::parse_draft(&rust).err(),
            Some(HostError::Config),
            "{unused}"
        );
    }
    Ok(())
}

fn many_connections(count: usize) -> String {
    let base = host_config(
        Some("rust-runner"),
        "linux/arm64",
        "velnor-mac",
        &["velnor"],
    );
    let tail = &base[base.find("[host]").unwrap_or_default()..];
    let mut connections = String::new();
    for index in 0..count {
        let id = index + 1;
        let _ = write!(
            connections,
            "[[connections]]\nconnection_id = \"c{index}\"\nrepository_id = {id}\nrepository = \"tailrocks/r{index}\"\ncredential_ref = \"keychain:com.tailrocks.velnor.host/c{index}\"\n[connections.scale_set]\nname = \"s{index}\"\nlabels = [\"velnor\", \"s{index}\"]\n[connections.source_policy]\nmode = \"branch_restricted\"\nbranches = [\"main\"]\ntag_prefixes = []\nevents = [\"push\"]\npull_request_rules = []\n"
        );
    }
    format!("schema = 2\n{connections}{tail}")
}

#[test]
fn a_config_with_more_connections_than_the_census_carries_is_refused() -> Result<(), HostError> {
    let limit = velnor_runner_host::MAX_CONNECTIONS;
    HostConfig::parse_draft(&many_connections(limit))?;
    assert_eq!(
        HostConfig::parse_draft(&many_connections(limit + 1)).err(),
        Some(HostError::TooManyConnections { limit })
    );
    Ok(())
}
