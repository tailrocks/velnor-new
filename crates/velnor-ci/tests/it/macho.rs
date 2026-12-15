// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

pub(crate) mod bundle;
mod cli;
mod codesign;
mod host;
mod image;
mod signature;
mod structure;
mod superblob;

use velnor_ci::macho::{
    Expectation, MachoArch, MachoError, Minos, Report, check, host_runnable, parse_minos,
    physical_host_arch,
};

use self::image::{Image, wide};

pub(super) const ARM64_ZIG: &str = "hello-aarch64-apple-darwin";
pub(super) const X86_64_ZIG: &str = "hello-x86_64-apple-darwin";
pub(super) const ARM64_LD64: &str = "hello-aarch64-apple-darwin-ld64";
pub(super) const X86_64_LD64: &str = "hello-x86_64-apple-darwin-ld64";
pub(super) const ARM64_CODESIGN: &str = "hello-aarch64-apple-darwin-codesign";

pub(super) fn target(text: &str) -> Minos {
    parse_minos(text).unwrap_or_else(|e| unreachable!("{e}"))
}

pub(super) fn check_against(
    image: &Image,
    arch: MachoArch,
    deployment_target: &str,
) -> Result<Report, MachoError> {
    check(
        &image.bytes,
        &Expectation {
            arch,
            max_minos: target(deployment_target),
        },
    )
}

pub(super) fn check_at_11(image: &Image, arch: MachoArch) -> Result<Report, MachoError> {
    check_against(image, arch, "11.0")
}

#[test]
fn every_real_fixture_passes_and_only_zigs_intel_output_is_unsigned() {
    for (name, arch, signed) in [
        (ARM64_ZIG, MachoArch::Arm64, true),
        (ARM64_LD64, MachoArch::Arm64, true),
        (ARM64_CODESIGN, MachoArch::Arm64, true),
        (X86_64_LD64, MachoArch::X86_64, true),
        (X86_64_ZIG, MachoArch::X86_64, false),
    ] {
        let image = Image::fixture(name);
        let report = check_at_11(&image, arch).unwrap_or_else(|e| unreachable!("{name}: {e}"));
        assert_eq!(report.arch, arch, "{name}");
        assert_eq!(report.minos.to_string(), "11.0", "{name}");
        match report.signed_pages {
            Some(pages) => {
                let page = 1usize << image.bytes[image.directory() + 39];
                assert!(signed, "{name}");
                assert_eq!(wide(pages), image.signature().0.div_ceil(page), "{name}");
            }
            None => assert!(!signed, "{name}"),
        }
    }
}

#[test]
fn a_newer_deployment_target_accepts_what_an_older_one_does() {
    let image = Image::fixture(ARM64_LD64);
    assert!(check_against(&image, MachoArch::Arm64, "26.0").is_ok());
}

#[test]
fn host_runnable_needs_the_native_architecture_and_a_new_enough_host() {
    let eleven = target("11.0");
    let twenty_six = target("26.0");
    for (arch, minos, host_arch, host_version, runnable) in [
        (MachoArch::Arm64, eleven, "arm64", "15.8.2", true),
        (MachoArch::Arm64, twenty_six, "arm64", "15.8.2", false),
        (MachoArch::Arm64, eleven, "x86_64", "15.8.2", false),
        (MachoArch::X86_64, eleven, "arm64", "15.8.2", false),
        (MachoArch::X86_64, eleven, "x86_64", "15.8", true),
        (MachoArch::X86_64, twenty_six, "x86_64", "26.0", true),
    ] {
        assert_eq!(
            host_runnable(arch, minos, host_arch, host_version),
            Ok(runnable),
            "{arch} {minos} on {host_arch} {host_version}"
        );
    }
}

#[test]
fn host_runnable_compares_the_patch_level_of_the_declared_minimum() {
    let mut image = Image::fixture(X86_64_ZIG);
    let at = image.command(image::LC_BUILD_VERSION) + 12;
    image.set_le32(at, 11 << 16 | 1);
    let minos = check_against(&image, MachoArch::X86_64, "11.1")
        .unwrap_or_else(|e| unreachable!("{e}"))
        .minos;
    assert_eq!(minos.to_string(), "11.0.1");
    assert_eq!(
        host_runnable(MachoArch::X86_64, minos, "x86_64", "11.0"),
        Ok(false)
    );
    assert_eq!(
        host_runnable(MachoArch::X86_64, minos, "x86_64", "11.0.1"),
        Ok(true)
    );
    assert_eq!(
        host_runnable(MachoArch::X86_64, minos, "x86_64", "11.1"),
        Ok(true)
    );
}

#[test]
fn a_translated_process_reports_the_physical_architecture_not_the_one_it_runs_as() {
    for (uname, arm64_capable, physical) in [
        ("x86_64", Some("1"), "arm64"),
        ("arm64", Some("1"), "arm64"),
        ("x86_64", None, "x86_64"),
        ("x86_64", Some("0"), "x86_64"),
    ] {
        assert_eq!(physical_host_arch(uname, arm64_capable), physical);
    }
    let eleven = target("11.0");
    let rosetta = physical_host_arch("x86_64", Some("1"));
    assert_eq!(
        host_runnable(MachoArch::Arm64, eleven, rosetta, "15.8.2"),
        Ok(true)
    );
    assert_eq!(
        host_runnable(MachoArch::X86_64, eleven, rosetta, "15.8.2"),
        Ok(false)
    );
}

#[test]
fn an_unreadable_host_version_or_architecture_is_refused() {
    let eleven = target("11.0");
    for (host_arch, host_version) in [
        ("arm64", ""),
        ("arm64", "15"),
        ("arm64", "15.8.2.1"),
        ("arm64", "15.x"),
        ("arm64", "15.8.2\n"),
        ("arm64", "15.8.-1"),
        ("arm64", "15.8.999"),
        ("aarch64", "15.8.2"),
        ("i386", "15.8.2"),
        ("", "15.8.2"),
    ] {
        assert_eq!(
            host_runnable(MachoArch::Arm64, eleven, host_arch, host_version),
            Err(MachoError::HostVersion),
            "{host_arch:?} {host_version:?}"
        );
    }
}

#[cfg(target_os = "macos")]
#[test]
fn reports_host_runnable() {
    let arm64_machine = std::process::Command::new("/usr/sbin/sysctl")
        .args(["-n", "hw.optional.arm64"])
        .output()
        .is_ok_and(|output| output.stdout.starts_with(b"1"));
    let (native, foreign, arch) = if arm64_machine {
        (ARM64_ZIG, X86_64_ZIG, "arm64")
    } else {
        (X86_64_ZIG, ARM64_ZIG, "x86_64")
    };
    let foreign_arch = if arch == "arm64" { "x86_64" } else { "arm64" };
    let dir = crate::scratch_path("velnor-ci-macho", "host");
    std::fs::create_dir_all(dir.path()).unwrap_or_else(|e| unreachable!("{e}"));
    for (fixture, fixture_arch, expected) in [
        (native, arch, "host_runnable=true\n"),
        (foreign, foreign_arch, "host_runnable=false\n"),
    ] {
        let outputs = dir.join(format!("{fixture}.out"));
        let _ = std::fs::remove_file(&outputs);
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
            .args(["release", "check-macho"])
            .arg(Image::path(fixture))
            .args(["--arch", fixture_arch, "--deployment-target", "11.0"])
            .arg("--report-host-runnable")
            .env("GITHUB_OUTPUT", &outputs)
            .output()
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert!(output.status.success(), "{fixture}: {output:?}");
        let stdout = String::from_utf8_lossy(&output.stdout);
        assert_eq!(stdout.lines().count(), 1, "{fixture}: {stdout}");
        assert!(stdout.starts_with("ok:"), "{fixture}: {stdout}");
        let written = std::fs::read_to_string(&outputs).unwrap_or_default();
        assert_eq!(written, expected, "{fixture}");
    }
}
