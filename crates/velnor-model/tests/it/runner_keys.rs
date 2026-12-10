// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;

use velnor_model::{ReleaseRunners, RunnerLabel, RustCiConfig, TrustedRunners};

#[test]
fn runner_keys_lists_every_declared_pool_under_its_key() -> Result<(), Box<dyn Error>> {
    let label = |text: &str| RunnerLabel::new(text);
    let mut config = RustCiConfig::default_for(ReleaseRunners::Ubuntu2604);
    config.runner = label("build-pool")?;
    config.cleanup_runner = Some(label("cleanup-pool")?);
    config.gate_runner = label("gate-pool")?;
    config.credential_runner = Some(label("credential-pool")?);
    config.trusted_runners = TrustedRunners::new(vec![
        (label("build-pool")?, label("trusted-pool")?),
        (label("mirror-pool")?, label("mirror-trusted-pool")?),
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
