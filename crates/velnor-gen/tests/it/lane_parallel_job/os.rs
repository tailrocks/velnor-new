// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_gen::{GenerateError, expected_files};
use velnor_model::Os;
use velnor_rust::{DetectError, ExclusiveLane, Reason};

use super::hosted_docker::{BASE, EXCLUSIVE};
use crate::facts::TestResult;
use crate::feature_lanes::lane_view;

const PIN: &str = "0.1.125";
const MACOS_ROOT: &str = "runner = 'macos-15'\nhosted = true\n";
const UBUNTU_LANE: &str = "runner = 'ubuntu-slim'\nhosted = true\n";

fn generate(config: &str) -> Result<Result<(), GenerateError>, Box<dyn std::error::Error>> {
    Ok(expected_files(&lane_view(PIN, config)?).map(|_| ()))
}

fn accepted(config: &str) -> TestResult {
    generate(config)?.map_err(|error| format!("{config:?}: {error}").into())
}

fn reason(config: &str) -> Result<Reason, Box<dyn std::error::Error>> {
    match generate(config)? {
        Err(GenerateError::Detect(DetectError::Invalid { reason, .. })) => Ok(reason),
        Err(other) => Err(format!("{config:?}: another error: {other}").into()),
        Ok(()) => Err(format!("{config:?}: accepted").into()),
    }
}

#[test]
fn an_exclusive_lane_on_another_os_than_the_root_is_refused() -> TestResult {
    let config = format!("{MACOS_ROOT}{BASE}{UBUNTU_LANE}{EXCLUSIVE}");
    assert_eq!(
        reason(&config)?,
        Reason::ExclusiveLane(ExclusiveLane::OsMismatch {
            lane: ". (local-mode)".to_owned(),
            lane_os: Os::Linux,
            root_os: Os::Macos,
        })
    );
    Ok(())
}

#[test]
fn an_exclusive_lane_on_the_roots_os_is_accepted() -> TestResult {
    accepted(&format!(
        "{MACOS_ROOT}{BASE}{UBUNTU_LANE}os = 'macos'\n{EXCLUSIVE}"
    ))
}

#[test]
fn an_exclusive_lane_without_runner_or_os_inherits_the_roots_os() -> TestResult {
    accepted(&format!("{MACOS_ROOT}{BASE}{EXCLUSIVE}"))
}

#[test]
fn the_os_of_a_known_runner_label_is_derived() -> TestResult {
    let lane = "runner = 'macos-15'\nhosted = true\n";
    accepted(&format!("{MACOS_ROOT}{BASE}{lane}{EXCLUSIVE}"))?;
    let root = "runner = 'macos-15'\nhosted = true\nos = 'linux'\n";
    assert!(matches!(
        reason(&format!("{root}{BASE}{lane}{EXCLUSIVE}"))?,
        Reason::ExclusiveLane(ExclusiveLane::OsMismatch {
            lane_os: Os::Macos,
            root_os: Os::Linux,
            ..
        })
    ));
    Ok(())
}

#[test]
fn a_lane_on_another_os_that_is_not_exclusive_is_accepted() -> TestResult {
    accepted(&format!("{MACOS_ROOT}{BASE}{UBUNTU_LANE}"))
}

#[test]
fn an_unknown_os_is_refused_naming_its_key() -> TestResult {
    for (config, key) in [
        ("os = 'solaris'\n".to_owned(), "os"),
        (
            format!("{BASE}os = 'solaris'\n"),
            "test_lane.os",
        ),
    ] {
        assert!(
            matches!(reason(&config)?, Reason::InvalidValue { key: found, .. } if found == key),
            "{config}"
        );
    }
    Ok(())
}

#[test]
fn the_windows_and_macos_spellings_are_accepted() -> TestResult {
    accepted("os = 'windows'\n")?;
    accepted("os = 'macos'\n")?;
    accepted(&format!("{BASE}os = 'windows'\n"))
}

#[test]
fn an_exclusive_lane_needs_a_known_os_on_both_sides() -> TestResult {
    let custom_lane = "runner = 'velnor-box'\nhosted = false\n";
    assert!(matches!(
        reason(&format!("{MACOS_ROOT}{BASE}{custom_lane}{EXCLUSIVE}"))?,
        Reason::ExclusiveLane(ExclusiveLane::OsUndetermined {
            key: "test_lane.os",
            ..
        })
    ));
    let custom_root = "runner = 'velnor-box'\nhosted = false\n";
    assert!(matches!(
        reason(&format!("{custom_root}{BASE}{UBUNTU_LANE}{EXCLUSIVE}"))?,
        Reason::ExclusiveLane(ExclusiveLane::OsUndetermined { key: "os", .. })
    ));
    accepted(&format!(
        "{custom_root}os = 'linux'\n{BASE}{custom_lane}os = 'linux'\n{EXCLUSIVE}"
    ))
}
