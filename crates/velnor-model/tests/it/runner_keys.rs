// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_model::{ReleaseRunners, RunnerLabel, RustCiConfig, TrustedRunners};

#[test]
fn runner_keys_lists_every_declared_pool_under_its_key() -> Result<(), Box<dyn Error>> {
    let mut config = RustCiConfig::default_for(ReleaseRunners::Ubuntu2604);
    config.runner = RunnerLabel::new("build-pool")?;
    config.cleanup_runner = Some(RunnerLabel::new("cleanup-pool")?);
    config.gate_runner = RunnerLabel::new("gate-pool")?;
    config.credential_runner = Some(RunnerLabel::new("credential-pool")?);
    config.trusted_runners = TrustedRunners::new(vec![
        (
            RunnerLabel::new("build-pool")?,
            RunnerLabel::new("trusted-pool")?,
        ),
        (
            RunnerLabel::new("mirror-pool")?,
            RunnerLabel::new("mirror-trusted-pool")?,
        ),
    ]);
    let keys: Vec<(&str, &str)> = config
        .runner_keys()
        .map(|(key, label)| (key, label.as_str()))
        .collect();
    for expected in [
        ("runner", "build-pool"),
        ("cleanup_runner", "cleanup-pool"),
        ("gate_runner", "gate-pool"),
        ("credential_runner", "credential-pool"),
        ("trusted_runner", "trusted-pool"),
        ("crates_mirror.trusted_runner", "mirror-trusted-pool"),
    ] {
        assert!(keys.contains(&expected), "{expected:?} not in {keys:?}");
    }
    Ok(())
}

#[test]
fn an_unset_gate_runner_defaults_to_the_runner_and_is_not_declared() {
    let config = RustCiConfig::default_for(ReleaseRunners::Ubuntu2604);
    assert!(!config.gate_declared());
}
