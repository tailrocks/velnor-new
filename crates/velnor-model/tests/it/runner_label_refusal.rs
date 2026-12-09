// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_model::{RUNNER_ARM64, RUNNER_X64, RunnerArch, RunnerLabel, refused_runner_label};

const REFUSED: &[(&str, &str)] = &[
    ("ubuntu-latest", "ubuntu-26.04"),
    ("Ubuntu-Latest", "ubuntu-26.04"),
    ("UBUNTU-LATEST", "ubuntu-26.04"),
    ("ubuntu-24.04", "ubuntu-26.04"),
    ("UBUNTU-24.04", "ubuntu-26.04"),
    ("ubuntu-22.04", "ubuntu-26.04"),
    ("ubuntu-20.04", "ubuntu-26.04"),
    ("ubuntu-18.04-arm", "ubuntu-26.04-arm"),
    ("ubuntu-24.04-arm", "ubuntu-26.04-arm"),
    ("Ubuntu-22.04-ARM", "ubuntu-26.04-arm"),
    ("ubuntu-28.04", "ubuntu-26.04"),
    ("ubuntu-24.04-scale-set", "ubuntu-26.04-scale-set"),
    ("ubuntu-22.04-scale-set", "ubuntu-26.04-scale-set"),
    ("Ubuntu-24.04-Scale-Set", "ubuntu-26.04-scale-set"),
    ("ubuntu-24.04-arm64", "ubuntu-26.04-arm64"),
    ("ubuntu-24.04-armx", "ubuntu-26.04-armx"),
    ("ubuntu-20.04-ci-fast", "ubuntu-26.04-ci-fast"),
];

const ALLOWED: &[&str] = &[
    "ubuntu-26.04",
    "UBUNTU-26.04",
    "ubuntu-26.04-arm",
    "ubuntu-26.04-ARM",
    "ubuntu-slim",
    "ubuntu-26.04-scale-set",
    "ubuntu-26.04-arm64",
    "ubuntu-latest-box",
    "ubuntu-24.04x",
    "ubuntu-24.0",
    "ubuntu-",
    "my-ubuntu-24.04",
    "velnor-ubuntu-latest",
    "velnor-mac",
    "macos-15",
];

fn names_exactly_the_recommendation(message: &str, label: &str, replacement: &str) {
    assert!(
        message.contains(&format!("{label:?}")),
        "{label}: {message}"
    );
    assert!(
        message.ends_with(&format!("use \"{replacement}\"")),
        "{label}: {message}"
    );
}

#[test]
fn every_retired_label_is_refused_with_the_exact_recommendation() {
    for (label, replacement) in REFUSED {
        let message =
            refused_runner_label(label).unwrap_or_else(|| panic!("{label} must be refused"));
        names_exactly_the_recommendation(&message, label, replacement);
        let error = RunnerLabel::new(*label)
            .err()
            .unwrap_or_else(|| panic!("{label} must not construct"));
        names_exactly_the_recommendation(&error.to_string(), label, replacement);
    }
}

#[test]
fn a_retired_stem_is_refused_with_any_suffix_so_a_scale_set_cannot_carry_it() {
    for stem in [
        "ubuntu-24.04",
        "ubuntu-22.04",
        "ubuntu-20.04",
        "Ubuntu-99.99",
    ] {
        for suffix in ["-scale-set", "-arm64", "-x", "-a-b-c"] {
            let label = format!("{stem}{suffix}");
            assert!(refused_runner_label(&label).is_some(), "{label}");
            assert!(RunnerLabel::new(label.as_str()).is_err(), "{label}");
        }
    }
    for suffix in ["-scale-set", "-arm64", "-x"] {
        let label = format!("ubuntu-26.04{suffix}");
        assert!(refused_runner_label(&label).is_none(), "{label}");
        assert!(RunnerLabel::new(label.as_str()).is_ok(), "{label}");
    }
}

#[test]
fn the_refusal_says_that_the_suffix_of_a_runner_pool_stays_with_the_recommended_image() {
    for label in ["ubuntu-24.04-scale-set", "ubuntu-24.04", "ubuntu-latest"] {
        let message = refused_runner_label(label).unwrap_or_default();
        assert!(
            message.contains("other than \"ubuntu-26.04\" or the moving alias"),
            "{label}: {message}"
        );
        assert!(
            message.contains("each with the same suffix when a runner pool needs one"),
            "{label}: {message}"
        );
        assert!(
            !message.contains("never on another Ubuntu image"),
            "{label}: {message}"
        );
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
fn only_the_fallback_constructor_builds_a_label_and_it_is_the_pinned_runner() {
    assert_eq!(RunnerLabel::fallback(RunnerArch::X64).as_str(), RUNNER_X64);
    assert_eq!(
        RunnerLabel::fallback(RunnerArch::Arm64).as_str(),
        RUNNER_ARM64
    );
    assert!(RunnerLabel::new(RunnerLabel::fallback(RunnerArch::X64).as_str()).is_ok());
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
