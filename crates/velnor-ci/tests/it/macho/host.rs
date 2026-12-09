// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use std::path::Path;

use velnor_ci::cli::CheckMachoArgs;
use velnor_ci::error::CiError;
use velnor_ci::io::{HostFacts, check_macho_with};
use velnor_ci::macho::{MachoArch, MachoError};

use super::image::Image;
use super::{ARM64_ZIG, X86_64_ZIG, target};

fn args(fixture: &str, arch: MachoArch, deployment_target: &str, report: bool) -> CheckMachoArgs {
    CheckMachoArgs {
        file: Image::path(fixture),
        arch,
        deployment_target: target(deployment_target),
        report_host_runnable: report,
    }
}

fn host(uname_arch: &str, arm64_capable: Option<&str>, os_version: &str) -> HostFacts {
    HostFacts {
        uname_arch: uname_arch.to_owned(),
        arm64_capable: arm64_capable.map(str::to_owned),
        os_version: os_version.to_owned(),
    }
}

fn report(
    arguments: &CheckMachoArgs,
    facts: Result<HostFacts, MachoError>,
    outputs: &Path,
) -> Result<String, CiError> {
    check_macho_with(arguments, || facts, Some(outputs))
}

#[test]
fn the_host_runnable_line_follows_the_native_architecture_and_the_host_version() {
    let dir = crate::scratch_path("velnor-ci-macho", "host-line");
    std::fs::create_dir_all(dir.path()).unwrap_or_else(|e| unreachable!("{e}"));
    let cases = [
        (
            ARM64_ZIG,
            MachoArch::Arm64,
            host("arm64", Some("1"), "15.8.2"),
            "true",
        ),
        (
            ARM64_ZIG,
            MachoArch::Arm64,
            host("arm64", Some("1"), "10.15.7"),
            "false",
        ),
        (
            ARM64_ZIG,
            MachoArch::Arm64,
            host("x86_64", None, "15.8.2"),
            "false",
        ),
        (
            X86_64_ZIG,
            MachoArch::X86_64,
            host("x86_64", None, "15.8.2"),
            "true",
        ),
        (
            X86_64_ZIG,
            MachoArch::X86_64,
            host("x86_64", Some("1"), "15.8.2"),
            "false",
        ),
        (
            ARM64_ZIG,
            MachoArch::Arm64,
            host("x86_64", Some("1"), "15.8.2"),
            "true",
        ),
    ];
    for (index, (fixture, arch, facts, expected)) in cases.into_iter().enumerate() {
        let outputs = dir.join(format!("outputs-{index}"));
        let arguments = args(fixture, arch, "11.0", true);
        let stdout = report(&arguments, Ok(facts.clone()), &outputs)
            .unwrap_or_else(|e| unreachable!("{fixture} on {facts:?}: {e}"));
        assert!(stdout.starts_with("ok: "), "{stdout}");
        assert_eq!(stdout.matches('\n').count(), 1, "{stdout}");
        assert_eq!(
            std::fs::read_to_string(&outputs).unwrap_or_default(),
            format!("host_runnable={expected}\n"),
            "{fixture} on {facts:?}"
        );
    }
}

#[test]
fn host_facts_are_neither_read_nor_reported_unless_asked_for() {
    let dir = crate::scratch_path("velnor-ci-macho", "host-off");
    std::fs::create_dir_all(dir.path()).unwrap_or_else(|e| unreachable!("{e}"));
    let outputs = dir.join("outputs");
    let asked = Cell::new(false);
    let arguments = args(ARM64_ZIG, MachoArch::Arm64, "11.0", false);
    let stdout = check_macho_with(
        &arguments,
        || {
            asked.set(true);
            Err(MachoError::HostVersion)
        },
        Some(&outputs),
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(stdout.starts_with("ok: "));
    assert!(!asked.get());
    assert!(!outputs.exists());
}

#[test]
fn unreadable_host_facts_or_a_refused_file_leave_no_host_runnable_line() {
    let dir = crate::scratch_path("velnor-ci-macho", "host-refused");
    std::fs::create_dir_all(dir.path()).unwrap_or_else(|e| unreachable!("{e}"));
    let outputs = dir.join("outputs");
    let arguments = args(ARM64_ZIG, MachoArch::Arm64, "11.0", true);
    let unreadable = report(&arguments, Err(MachoError::HostVersion), &outputs);
    assert_eq!(
        unreadable.map_err(|e| e.to_string()),
        Err("cannot read the macOS host version".to_owned())
    );
    let garbled = report(
        &arguments,
        Ok(host("arm64", Some("1"), "fifteen")),
        &outputs,
    );
    assert_eq!(
        garbled.map_err(|e| e.to_string()),
        Err("cannot read the macOS host version".to_owned())
    );
    let wrong_arch = args(ARM64_ZIG, MachoArch::X86_64, "11.0", true);
    let refused = report(
        &wrong_arch,
        Ok(host("arm64", Some("1"), "15.8.2")),
        &outputs,
    );
    assert_eq!(
        refused.map_err(|e| e.to_string()),
        Err("the Mach-O architecture is arm64, expected x86_64".to_owned())
    );
    assert!(!outputs.exists());
}
