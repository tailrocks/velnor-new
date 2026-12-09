// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{
    RUNNER_ARM64, RUNNER_X64, ReleaseRunners, RunnerArch, RunnerLabel, refused_runner_label,
};

const REFUSED: &[&str] = &[
    "ubuntu-latest",
    "Ubuntu-Latest",
    "UBUNTU-LATEST",
    "ubuntu-24.04",
    "UBUNTU-24.04",
    "ubuntu-22.04",
    "ubuntu-20.04",
    "ubuntu-18.04-arm",
    "ubuntu-24.04-arm",
    "Ubuntu-22.04-ARM",
    "ubuntu-28.04",
];

const ALLOWED: &[&str] = &[
    "ubuntu-26.04",
    "UBUNTU-26.04",
    "ubuntu-26.04-arm",
    "ubuntu-26.04-ARM",
    "ubuntu-slim",
    "ubuntu-26.04-scale-set",
    "ubuntu-24.04-scale-set",
    "ubuntu-latest-box",
    "ubuntu-24.04-arm64",
    "ubuntu-24.04-armx",
    "ubuntu-24.0",
    "ubuntu-",
    "my-ubuntu-24.04",
    "velnor-ubuntu-latest",
    "velnor-mac",
    "macos-15",
];

fn recommendation(label: &str) -> String {
    let replacement = if label.to_ascii_lowercase().ends_with("-arm") {
        RUNNER_ARM64
    } else {
        RUNNER_X64
    };
    format!("use \"{replacement}\"")
}

fn names_exactly_the_recommendation(message: &str, label: &str) {
    assert!(
        message.contains(&format!("{label:?}")),
        "{label}: {message}"
    );
    assert!(
        message.contains(&recommendation(label)),
        "{label}: {message}"
    );
    let other = if recommendation(label).contains("-arm") {
        format!("use \"{RUNNER_X64}\"")
    } else {
        format!("use \"{RUNNER_ARM64}\"")
    };
    assert!(!message.contains(&other), "{label}: {message}");
}

#[test]
fn every_retired_label_is_refused_with_the_exact_recommendation() {
    for label in REFUSED {
        let message =
            refused_runner_label(label).unwrap_or_else(|| panic!("{label} must be refused"));
        assert!(
            message.ends_with(&recommendation(label)),
            "{label}: {message}"
        );
        names_exactly_the_recommendation(&message, label);
        let error = RunnerLabel::new(*label)
            .err()
            .unwrap_or_else(|| panic!("{label} must not construct"));
        names_exactly_the_recommendation(&error.to_string(), label);
    }
}

#[test]
fn an_arm_suffix_of_any_case_recommends_the_arm_image() {
    let arm = refused_runner_label("Ubuntu-22.04-ARM").unwrap_or_default();
    assert!(arm.ends_with("use \"ubuntu-26.04-arm\""), "{arm}");
    let x64 = refused_runner_label("ubuntu-24.04").unwrap_or_default();
    assert!(x64.ends_with("use \"ubuntu-26.04\""), "{x64}");
}

#[test]
fn the_alias_is_refused_whatever_its_case() {
    for label in ["ubuntu-latest", "Ubuntu-Latest", "UBUNTU-LATEST"] {
        assert!(RunnerLabel::new(label).is_err(), "{label}");
    }
}

#[test]
fn any_other_ubuntu_version_is_refused_not_only_the_two_named_ones() {
    for label in ["ubuntu-20.04", "ubuntu-18.04-arm", "ubuntu-28.04"] {
        assert!(refused_runner_label(label).is_some(), "{label}");
    }
}

#[test]
fn a_label_that_only_resembles_a_retired_one_stays_valid() {
    for label in ALLOWED {
        assert!(RunnerLabel::new(*label).is_ok(), "{label} must construct");
        assert!(refused_runner_label(label).is_none(), "{label}");
    }
}

#[test]
fn the_documented_default_runner_is_ubuntu_26_04() {
    let config = velnor_model::RustCiConfig::default();
    assert_eq!(config.runner.as_str(), RUNNER_X64);
    assert_eq!(config.fork_runner.as_str(), RUNNER_X64);
    assert!(config.hosted_runners.contains(&config.runner));
    assert!(
        !config
            .hosted_runners
            .contains(&RunnerLabel::from_static(RUNNER_ARM64))
    );
}

#[test]
fn below_the_helper_gate_the_default_runner_is_the_legacy_hosted_label() {
    let config = velnor_model::RustCiConfig::default_for(ReleaseRunners::BelowHelperGate);
    let legacy = format!("ubuntu-{}", "latest");
    assert_eq!(config.runner.as_str(), legacy);
    assert_eq!(config.fork_runner.as_str(), legacy);
    assert!(config.hosted_runners.contains(&config.runner));
}

#[test]
fn only_the_fallback_constructor_builds_a_retired_label_and_new_still_refuses_it() {
    let legacy = RunnerLabel::fallback(ReleaseRunners::BelowHelperGate, RunnerArch::X64);
    assert_eq!(legacy.as_str(), ReleaseRunners::BelowHelperGate.hosted());
    assert!(RunnerLabel::new(legacy.as_str()).is_err());
    let arm = RunnerLabel::fallback(ReleaseRunners::BelowHelperGate, RunnerArch::Arm64);
    assert!(RunnerLabel::new(arm.as_str()).is_err());
    assert_eq!(
        RunnerLabel::fallback(ReleaseRunners::Ubuntu2604, RunnerArch::Arm64).as_str(),
        RUNNER_ARM64
    );
}

const HOSTED_BY_GITHUB: &[&str] = &[
    "ubuntu-latest",
    "Ubuntu-24.04",
    "ubuntu-24.04-arm",
    "ubuntu-22.04",
    "UBUNTU-22.04-ARM",
];

const NOT_HOSTED_BY_GITHUB: &[&str] = &[
    "ubuntu-20.04",
    "ubuntu-18.04-arm",
    "ubuntu-20.04-arm",
    "ubuntu-25.10",
    "ubuntu-28.04",
    "ubuntu-99.99",
];

#[test]
fn only_the_labels_github_really_hosts_look_github_hosted_so_a_pinned_generator_keeps_its_rules() {
    for label in HOSTED_BY_GITHUB {
        assert!(velnor_model::looks_github_hosted(label), "{label}");
    }
    for label in NOT_HOSTED_BY_GITHUB {
        assert!(!velnor_model::looks_github_hosted(label), "{label}");
        assert!(refused_runner_label(label).is_some(), "{label}");
    }
}
