// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use velnor_ci::macho::{self, Expectation, MachoArch, MachoError as Error};
use velnor_release::MacosVersion;

mod cli_tests;
mod load_commands;

const ARM64: MachoArch = MachoArch::Arm64;
const X64: MachoArch = MachoArch::X86_64;

const ARM: &str = "hello-aarch64-apple-darwin-ld64";
const INTEL: &str = "hello-x86_64-apple-darwin-ld64";
const ZIG_ARM: &str = "hello-aarch64-apple-darwin";
const ZIG_INTEL: &str = "hello-x86_64-apple-darwin";
fn path(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/it/data/macho")
        .join(name)
}

fn fixture(name: &str) -> Vec<u8> {
    fs::read(path(name)).unwrap_or_else(|e| unreachable!("{name}: {e}"))
}

fn expect(arch: MachoArch, version: &str) -> Expectation {
    Expectation {
        arch,
        max_minos: macho::parse_minos(version).unwrap_or_else(|e| unreachable!("{e}")),
    }
}

fn array<const N: usize>(bytes: &[u8], offset: usize) -> [u8; N] {
    bytes[offset..offset + N]
        .try_into()
        .unwrap_or_else(|_| unreachable!())
}

fn size(value: u64) -> usize {
    usize::try_from(value).unwrap_or_else(|_| unreachable!())
}

fn word(value: usize) -> u32 {
    u32::try_from(value).unwrap_or_else(|_| unreachable!())
}

fn le32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(array(bytes, offset))
}

fn le64(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(array(bytes, offset))
}

fn be32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_be_bytes(array(bytes, offset))
}

fn put_le32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn put_le64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn put_be32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_be_bytes());
}

fn command(bytes: &[u8], kind: u32) -> usize {
    let mut offset = 32;
    for _ in 0..le32(bytes, 16) {
        if le32(bytes, offset) == kind {
            return offset;
        }
        offset += size(u64::from(le32(bytes, offset + 4)));
    }
    unreachable!("missing load command {kind:#x}")
}

fn text_segment(bytes: &[u8]) -> usize {
    let mut offset = 32;
    for _ in 0..le32(bytes, 16) {
        if le32(bytes, offset) == 0x19 && &bytes[offset + 8..offset + 14] == b"__TEXT" {
            return offset;
        }
        offset += size(u64::from(le32(bytes, offset + 4)));
    }
    unreachable!("missing text segment")
}

fn signature(bytes: &[u8]) -> (usize, usize) {
    let cmd = command(bytes, 0x1d);
    let superblob = size(u64::from(le32(bytes, cmd + 8)));
    assert_eq!(be32(bytes, superblob), 0xfade_0cc0);
    let count = size(u64::from(be32(bytes, superblob + 8)));
    for index in 0..count {
        let entry = superblob + 12 + 8 * index;
        if be32(bytes, entry) == 0 {
            return (
                superblob,
                superblob + size(u64::from(be32(bytes, entry + 4))),
            );
        }
    }
    unreachable!("missing CodeDirectory")
}

fn bad_signature(reason: &'static str) -> Error {
    Error::SignatureMalformed(reason)
}

fn unsupported(reason: &'static str) -> Error {
    Error::SignatureUnsupported(reason)
}

fn layout() -> Error {
    unsupported("unsupported CodeDirectory layout")
}

fn reject(bytes: &[u8], arch: MachoArch, expected: Error) {
    assert_eq!(macho::check(bytes, &expect(arch, "11.0")), Err(expected));
}

#[test]
fn genuine_fixtures_verify_with_expected_signing() {
    for (name, arch, signed_pages) in [
        (ARM, ARM64, Some(70)),
        (INTEL, X64, Some(68)),
        ("hello-x86_64-apple-darwin-codesign", X64, Some(68)),
        (ZIG_ARM, ARM64, Some(70)),
        (ZIG_INTEL, X64, None),
    ] {
        let report = macho::check(&fixture(name), &expect(arch, "11.0"))
            .unwrap_or_else(|e| unreachable!("{name}: {e}"));
        assert_eq!(report.arch, arch);
        assert_eq!(report.minos.to_string(), "11.0");
        assert_eq!(report.signed_pages, signed_pages, "{name}");
    }
}

#[test]
fn deployment_versions_and_host_runnability() {
    let eleven = macho::parse_minos("11.0").unwrap_or_else(|e| unreachable!("{e}"));
    let twenty_six = macho::parse_minos("26.0").unwrap_or_else(|e| unreachable!("{e}"));
    for (minos, arch, version, expected) in [
        (eleven, "arm64", "15.8.2", Ok(true)),
        (twenty_six, "arm64", "15.8.2", Ok(false)),
        (eleven, "x86_64", "15.8.2", Ok(false)),
        (eleven, "arm64", "bad", Err(Error::HostVersion)),
        (eleven, "unknown", "15.8.2", Err(Error::HostVersion)),
    ] {
        assert_eq!(macho::host_runnable(ARM64, minos, arch, version), expected);
    }
    let parsed = MacosVersion::parse("11.02").unwrap_or_else(|| unreachable!());
    assert_eq!(
        (parsed.major, parsed.minor, parsed.to_string()),
        (11, 2, "11.2".to_owned())
    );
    assert!(MacosVersion::parse("10.15") < MacosVersion::parse("11.0"));
    for invalid in [
        "11", "11.0.1", "9.0", "100.0", "11.100", "+11.0", "１１.0", "11.",
    ] {
        assert_eq!(MacosVersion::parse(invalid), None, "{invalid}");
        assert!(macho::parse_minos(invalid).is_err(), "{invalid}");
    }
}

#[test]
fn signed_pages_and_signature_presence_are_enforced() {
    for (name, arch) in [(ARM, ARM64), (INTEL, X64)] {
        let mut bytes = fixture(name);
        let main = command(&bytes, 0x8000_0028);
        let entry = size(le64(&bytes, main + 8));
        bytes[entry] ^= 1;
        let page_shift = bytes[signature(&bytes).1 + 39];
        reject(&bytes, arch, Error::PageHash(word(entry >> page_shift)));
    }
    let mut bytes = fixture(ARM);
    let sig = command(&bytes, 0x1d);
    put_le32(&mut bytes, sig, 0);
    reject(&bytes, ARM64, Error::MissingSignature);
    let mut bytes = fixture(ARM);
    bytes.push(0);
    reject(
        &bytes,
        ARM64,
        bad_signature("signature does not end at the end of the file"),
    );
}

#[test]
fn code_directory_bounds_and_profile_are_enforced() {
    let data = fixture(ARM);
    let (_, dir) = signature(&data);
    let count = be32(&data, dir + 28);
    let limit = be32(&data, dir + 32);
    for slots in [0, count - 1] {
        let mut bytes = data.clone();
        put_be32(&mut bytes, dir + 28, slots);
        reject(
            &bytes,
            ARM64,
            Error::PageCount {
                found: slots,
                expected: count,
                limit,
            },
        );
    }
    for (offset, value, error) in [
        (32, limit - 1, bad_signature("invalid signed length")),
        (16, u32::MAX, bad_signature("invalid blob bounds")),
        (12, 0, bad_signature("CodeDirectory is not ad-hoc")),
        (20, u32::MAX, bad_signature("invalid blob bounds")),
        (24, u32::MAX, bad_signature("invalid blob bounds")),
        (8, 0x20700, layout()),
        (60, 1, layout()),
    ] {
        let mut bytes = data.clone();
        put_be32(&mut bytes, dir + offset, value);
        reject(&bytes, ARM64, error);
    }
    let mut bytes = data.clone();
    bytes[dir + 37] = 1;
    reject(&bytes, ARM64, Error::HashType(1));
    let mut bytes = data;
    put_be32(&mut bytes, dir + 8, 0x20500);
    put_be32(&mut bytes, dir + 92, u32::MAX);
    reject(&bytes, ARM64, layout());
    let mut bytes = fixture(INTEL);
    let (_, dir) = signature(&bytes);
    bytes[dir + 39] = 14;
    reject(&bytes, X64, layout());
}

fn malformed_secondary() -> (Vec<u8>, usize, usize, usize) {
    let mut bytes = fixture(ARM);
    let sig_command = command(&bytes, 0x1d);
    let (blob, dir) = signature(&bytes);
    let dir_len = size(u64::from(be32(&bytes, dir + 4)));
    assert_eq!(dir + dir_len, bytes.len());
    bytes.resize(bytes.len() + 84, 0);
    bytes.copy_within(dir..dir + dir_len, dir + 8);
    let cd = dir + 8;
    let child = cd + dir_len + 64;
    put_le32(&mut bytes, sig_command + 12, word(child + 12 - blob));
    put_be32(&mut bytes, blob + 4, word(child + 12 - blob));
    put_be32(&mut bytes, blob + 8, 2);
    put_be32(&mut bytes, blob + 16, word(cd - blob));
    put_be32(&mut bytes, blob + 20, 2);
    put_be32(&mut bytes, blob + 24, word(child - blob));
    put_be32(&mut bytes, cd + 4, word(dir_len + 64));
    put_be32(&mut bytes, child, 0xfade_0c01);
    put_be32(&mut bytes, child + 4, 12);
    (bytes, blob, cd, child)
}

#[test]
fn secondary_signature_metadata_is_bounded_and_authenticated() {
    let (data, blob, _, child) = malformed_secondary();
    for (offset, value, error) in [
        (blob + 20, 0, bad_signature("duplicate child slot")),
        (blob + 20, 0x1000, unsupported("unsupported child slot")),
        (child + 4, u32::MAX, bad_signature("invalid blob bounds")),
    ] {
        let mut bytes = data.clone();
        put_be32(&mut bytes, offset, value);
        reject(&bytes, ARM64, error);
    }
    let mut bytes = data.clone();
    put_be32(&mut bytes, blob + 20, 0x10000);
    put_be32(&mut bytes, child, 0xfade_0b01);
    reject(&bytes, ARM64, unsupported("nonempty CMS wrapper"));
}

fn cli(file: &Path, arch: &str, target: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_velnor-ci"));
    cmd.args(["release", "check-macho"]).arg(file).args([
        "--arch",
        arch,
        "--deployment-target",
        target,
    ]);
    cmd
}

fn output(command: &mut Command) -> Output {
    command.output().unwrap_or_else(|e| unreachable!("{e}"))
}

#[cfg(not(target_os = "macos"))]
#[test]
fn cli_refuses_host_reporting_without_macos() {
    let result = output(cli(&path(ARM), "arm64", "11.0").arg("--report-host-runnable"));
    assert_eq!(result.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&result.stderr).contains("cannot read the macOS host version"));
}

#[cfg(target_os = "macos")]
#[test]
fn reports_host_runnable() {
    let observed = output(Command::new("/usr/bin/uname").arg("-m").env_clear());
    assert!(observed.status.success());
    let host_arm = match observed.stdout.as_slice() {
        b"arm64\n" => true,
        b"x86_64\n" => false,
        _ => unreachable!("unexpected host architecture"),
    };
    let version = output(
        Command::new("/usr/bin/sw_vers")
            .arg("-productVersion")
            .env_clear(),
    );
    assert!(version.status.success());
    let version = std::str::from_utf8(&version.stdout).unwrap_or_else(|e| unreachable!("{e}"));
    let major: u16 = version
        .split('.')
        .next()
        .unwrap_or_else(|| unreachable!())
        .parse()
        .unwrap_or_else(|e| unreachable!("{e}"));
    let dir = crate::scratch_path("velnor-macho", "host");
    fs::create_dir_all(dir.path()).unwrap_or_else(|e| unreachable!("{e}"));
    for (name, arch, runnable) in [
        (ARM, "arm64", host_arm && major >= 11),
        (INTEL, "x86_64", !host_arm && major >= 11),
    ] {
        let file = dir.join(arch);
        fs::write(&file, "").unwrap_or_else(|e| unreachable!("{e}"));
        let result = output(
            cli(&path(name), arch, "11.0")
                .arg("--report-host-runnable")
                .env("PATH", "")
                .env("GITHUB_OUTPUT", &file),
        );
        assert_eq!(result.status.code(), Some(0));
        let stdout = String::from_utf8(result.stdout).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(stdout.starts_with("ok: "));
        assert_eq!(stdout.lines().count(), 1);
        assert!(stdout.ends_with('\n'));
        assert_eq!(
            fs::read_to_string(file).unwrap_or_else(|e| unreachable!("{e}")),
            format!("host_runnable={runnable}\n")
        );
    }
}
