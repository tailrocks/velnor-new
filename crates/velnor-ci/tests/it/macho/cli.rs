// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use super::image::{Image, LC_BUILD_VERSION, LC_CODE_SIGNATURE, LC_SOURCE_VERSION};
use super::signature::{arm64, edited};
use super::{ARM64_LD64, ARM64_ZIG, X86_64_ZIG};

fn velnor_ci(args: &[&str], file: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["release", "check-macho"])
        .arg(file)
        .args(args)
        .env_remove("GITHUB_OUTPUT")
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"))
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn a_good_file_prints_one_ok_line_and_exits_zero() {
    let output = velnor_ci(
        &["--arch", "arm64", "--deployment-target", "11.0"],
        &Image::path(ARM64_ZIG),
    );
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = stdout(&output);
    assert_eq!(text.matches('\n').count(), 1, "{text}");
    assert!(text.starts_with("ok: "), "{text}");
    assert!(
        text.contains(": arm64, minos 11.0, signed pages "),
        "{text}"
    );
    assert!(text.ends_with('\n'));
    let intel = velnor_ci(
        &["--arch", "x86_64", "--deployment-target", "11.0"],
        &Image::path(X86_64_ZIG),
    );
    assert_eq!(intel.status.code(), Some(0), "{intel:?}");
    assert!(stdout(&intel).ends_with(": x86_64, minos 11.0, unsigned\n"));
}

#[test]
fn a_refused_file_exits_one_with_the_message_on_stderr() {
    let dir = crate::scratch_path("velnor-ci-macho", "refused");
    let mut changed = Image::fixture(ARM64_LD64);
    changed.bytes[0x1800] ^= 1;
    let path = changed.write(dir.path(), "changed");
    let output = velnor_ci(&["--arch", "arm64", "--deployment-target", "11.0"], &path);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stdout(&output), "");
    assert!(
        stderr(&output).starts_with("velnor-ci: the code directory hash of page 1 does not match"),
        "{}",
        stderr(&output)
    );
    let wrong_arch = velnor_ci(
        &["--arch", "x86_64", "--deployment-target", "11.0"],
        &Image::path(ARM64_ZIG),
    );
    assert_eq!(wrong_arch.status.code(), Some(1));
    assert_eq!(
        stderr(&wrong_arch),
        "velnor-ci: the Mach-O architecture is arm64, expected x86_64\n"
    );
    let too_new = velnor_ci(
        &["--arch", "arm64", "--deployment-target", "10.15"],
        &Image::path(ARM64_ZIG),
    );
    assert_eq!(too_new.status.code(), Some(1));
    assert!(stderr(&too_new).starts_with("velnor-ci: the Mach-O requires macOS 11.0 or newer"));
}

#[test]
fn a_universal_binary_is_refused() {
    let dir = crate::scratch_path("velnor-ci-macho", "fat");
    let mut fat = Image::fixture(X86_64_ZIG);
    fat.set(0, &[0xca, 0xfe, 0xba, 0xbe]);
    let path = fat.write(dir.path(), "fat");
    let output = velnor_ci(&["--arch", "x86_64", "--deployment-target", "11.0"], &path);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "velnor-ci: universal (fat) Mach-O files are not supported; build one architecture per archive\n"
    );
}

#[test]
fn a_binary_without_a_minimum_macos_version_is_refused() {
    let dir = crate::scratch_path("velnor-ci-macho", "no-minos");
    let mut image = Image::fixture(X86_64_ZIG);
    image.retag(LC_BUILD_VERSION, LC_SOURCE_VERSION);
    let path = image.write(dir.path(), "no-minos");
    let output = velnor_ci(&["--arch", "x86_64", "--deployment-target", "11.0"], &path);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "velnor-ci: the Mach-O declares no minimum macOS version\n"
    );
}

#[test]
fn a_deployment_target_below_the_declared_minimum_is_refused_naming_both_versions() {
    let output = velnor_ci(
        &["--arch", "x86_64", "--deployment-target", "10.15"],
        &Image::path(X86_64_ZIG),
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "velnor-ci: the Mach-O requires macOS 11.0 or newer, above the deployment target 10.15\n"
    );
}

#[test]
fn an_arm64_binary_without_a_valid_adhoc_signature_is_refused() {
    let dir = crate::scratch_path("velnor-ci-macho", "unsigned-arm64");
    let mut unsigned = arm64();
    unsigned.retag(LC_CODE_SIGNATURE, LC_SOURCE_VERSION);
    let unsigned_path = unsigned.write(dir.path(), "unsigned");
    let output = velnor_ci(
        &["--arch", "arm64", "--deployment-target", "11.0"],
        &unsigned_path,
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "velnor-ci: the Mach-O has no embedded code signature, which arm64 macOS requires; the linker did not sign it\n"
    );

    let not_adhoc = edited(&arm64(), |parts| parts.set_cd32(12, 0x2_0000));
    let not_adhoc_path = not_adhoc.write(dir.path(), "not-adhoc");
    let output = velnor_ci(
        &["--arch", "arm64", "--deployment-target", "11.0"],
        &not_adhoc_path,
    );
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(stdout(&output), "");
    assert_eq!(
        stderr(&output),
        "velnor-ci: the code signature layout is not supported: the code directory is not ad-hoc signed\n"
    );
}

#[test]
fn an_invalid_argument_exits_two() {
    let file = Image::path(ARM64_ZIG);
    let arch = velnor_ci(&["--arch", "x86-64", "--deployment-target", "11.0"], &file);
    assert_eq!(arch.status.code(), Some(2), "{arch:?}");
    for target in ["11", "11.0.1", "9.0", "eleven"] {
        let output = velnor_ci(&["--arch", "arm64", "--deployment-target", target], &file);
        assert_eq!(output.status.code(), Some(2), "{target}: {output:?}");
        assert!(
            stderr(&output).contains(
                "deployment target must be an ASCII MAJOR.MINOR version with major at least 10"
            ),
            "{target}: {}",
            stderr(&output)
        );
    }
}

#[cfg(not(target_os = "macos"))]
#[test]
fn the_host_report_needs_the_macos_tools() {
    let dir = crate::scratch_path("velnor-ci-macho", "no-host");
    std::fs::create_dir_all(dir.path()).unwrap_or_else(|e| unreachable!("{e}"));
    let outputs = dir.join("outputs");
    let output = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["release", "check-macho"])
        .arg(Image::path(ARM64_ZIG))
        .args(["--arch", "arm64", "--deployment-target", "11.0"])
        .arg("--report-host-runnable")
        .env("GITHUB_OUTPUT", &outputs)
        .output()
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        stderr(&output),
        "velnor-ci: cannot read the macOS host version\n"
    );
    assert!(!outputs.exists());
}

#[test]
fn a_path_cannot_inject_a_workflow_command() {
    let dir = crate::scratch_path("velnor-ci-macho", "inert");
    let path = Image::fixture(ARM64_ZIG).write(dir.path(), "a::warning::b");
    let output = velnor_ci(&["--arch", "arm64", "--deployment-target", "11.0"], &path);
    assert_eq!(output.status.code(), Some(0), "{output:?}");
    let text = stdout(&output);
    assert!(text.contains("%3A%3A"), "{text}");
    assert!(!text.contains("::"), "{text}");
    assert_eq!(text.matches('\n').count(), 1);
    assert!(text.ends_with('\n'));
}

#[test]
fn a_fifo_exits_one_instead_of_blocking() {
    let dir = crate::scratch_path("velnor-ci-macho", "fifo");
    std::fs::create_dir_all(dir.path()).unwrap_or_else(|e| unreachable!("{e}"));
    let fifo = dir.join("pipe");
    crate::support::make_fifo(&fifo);
    let mut child = Command::new(env!("CARGO_BIN_EXE_velnor-ci"))
        .args(["release", "check-macho"])
        .arg(&fifo)
        .args(["--arch", "arm64", "--deployment-target", "11.0"])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap_or_else(|e| unreachable!("{e}")) {
            break status;
        }
        if started.elapsed() > Duration::from_secs(25) {
            let _ = child.kill();
            let _ = child.wait();
            unreachable!("check-macho blocked on a FIFO");
        }
        std::thread::sleep(Duration::from_millis(10));
    };
    assert_eq!(status.code(), Some(1));
}
