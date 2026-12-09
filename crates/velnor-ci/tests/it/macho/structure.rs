// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::macho::{MachoArch, MachoError};

use super::image::{
    HEADER, Image, LC_BUILD_VERSION, LC_LOAD_DYLINKER, LC_MAIN, LC_SOURCE_VERSION,
    LC_VERSION_MIN_IPHONEOS, LC_VERSION_MIN_MACOSX, long, wide,
};
use super::{ARM64_LD64, X86_64_ZIG, check_against, check_at_11};

fn intel() -> Image {
    Image::fixture(X86_64_ZIG)
}

fn refusal(image: &Image) -> MachoError {
    check_at_11(image, MachoArch::X86_64)
        .err()
        .unwrap_or_else(|| unreachable!("the mutated image was accepted"))
}

fn commands_refusal(image: &Image, needle: &str) {
    match refusal(image) {
        MachoError::LoadCommands { reason } => {
            assert!(reason.contains(needle), "{reason} should mention {needle}");
        }
        other => unreachable!("{other:?}"),
    }
}

#[test]
fn what_is_not_a_thin_macos_executable_of_the_architecture_is_refused() {
    let arm64 = Image::fixture(ARM64_LD64);
    assert_eq!(
        check_at_11(&arm64, MachoArch::X86_64),
        Err(MachoError::Architecture {
            found: "arm64".to_owned(),
            expected: MachoArch::X86_64
        })
    );
    assert_eq!(
        check_at_11(&intel(), MachoArch::Arm64),
        Err(MachoError::Architecture {
            found: "x86_64".to_owned(),
            expected: MachoArch::Arm64
        })
    );
    let mut other_cpu = intel();
    other_cpu.set_le32(4, 0x0100_0012);
    assert_eq!(
        refusal(&other_cpu).to_string(),
        "the Mach-O architecture is cputype 0x1000012, expected x86_64"
    );
    let script = Image {
        bytes: b"#!/bin/sh\necho hello, this is not a Mach-O file at all\n".to_vec(),
    };
    assert_eq!(
        refusal(&script),
        MachoError::NotMacho { magic: 0x622f_2123 }
    );
    let mut thin32 = intel();
    thin32.set_le32(0, 0xfeed_face);
    assert_eq!(
        refusal(&thin32),
        MachoError::NotMacho { magic: 0xfeed_face }
    );
    let mut fat = intel();
    fat.set(0, &[0xca, 0xfe, 0xba, 0xbe]);
    assert_eq!(refusal(&fat), MachoError::Fat);
    let mut library = intel();
    library.set_le32(12, 6);
    assert_eq!(
        refusal(&library),
        MachoError::NotExecutable { file_type: 6 }
    );
}

#[test]
fn a_truncated_file_is_refused_at_the_part_that_is_missing() {
    let whole = intel();
    for (kept, what) in [
        (2, "the Mach header"),
        (20, "the Mach header"),
        (100, "the load commands"),
        (whole.bytes.len() / 2, "a segment"),
    ] {
        let image = Image {
            bytes: whole.bytes[..kept].to_vec(),
        };
        assert_eq!(refusal(&image), MachoError::Truncated { what }, "{kept}");
    }
    let mut oversized = intel();
    oversized.set_le32(20, u32::MAX);
    assert_eq!(
        refusal(&oversized),
        MachoError::Truncated {
            what: "the load commands"
        }
    );
}

#[test]
fn the_minimum_macos_version_must_be_declared_once_and_not_exceed_the_target() {
    let mut patched = intel();
    let at = patched.command(LC_BUILD_VERSION) + 12;
    patched.set_le32(at, 11 << 16 | 1);
    assert_eq!(
        refusal(&patched).to_string(),
        "the Mach-O requires macOS 11.0.1 or newer, above the deployment target 11.0"
    );
    assert!(check_against(&patched, MachoArch::X86_64, "11.1").is_ok());
    let arm64 = Image::fixture(ARM64_LD64);
    assert_eq!(
        check_against(&arm64, MachoArch::Arm64, "10.15").map_err(|e| e.to_string()),
        Err(
            "the Mach-O requires macOS 11.0 or newer, above the deployment target 10.15".to_owned()
        )
    );

    let mut other_platform = intel();
    other_platform.set_le32(other_platform.command(LC_BUILD_VERSION) + 8, 2);
    assert_eq!(
        refusal(&other_platform),
        MachoError::Platform { platform: 2 }
    );

    let mut ios = intel();
    ios.retag(LC_SOURCE_VERSION, LC_VERSION_MIN_IPHONEOS);
    assert_eq!(refusal(&ios), MachoError::LegacyVersionCommand);

    let mut twice = intel();
    twice.retag(LC_SOURCE_VERSION, LC_VERSION_MIN_MACOSX);
    assert_eq!(
        refusal(&twice),
        MachoError::Duplicate {
            what: "macOS version declaration"
        }
    );

    let mut none = intel();
    none.retag(LC_BUILD_VERSION, LC_SOURCE_VERSION);
    assert_eq!(refusal(&none), MachoError::NoMinos);

    let mut legacy_only = intel();
    legacy_only.retag(LC_BUILD_VERSION, 0x7fff_0000);
    legacy_only.retag(LC_SOURCE_VERSION, LC_VERSION_MIN_MACOSX);
    let at = legacy_only.command(LC_VERSION_MIN_MACOSX) + 8;
    legacy_only.set_le32(at, 11 << 16);
    let report =
        check_at_11(&legacy_only, MachoArch::X86_64).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(report.minos.to_string(), "11.0");
}

#[test]
fn a_file_without_an_entry_point_in_an_executable_segment_is_refused() {
    let whole = intel();
    let mut header_only = Image {
        bytes: whole.bytes[..HEADER].to_vec(),
    };
    header_only.set_le32(16, 1);
    header_only.set_le32(20, 24);
    let mut version = [0u8; 24];
    version[..4].copy_from_slice(&0x32u32.to_le_bytes());
    version[4..8].copy_from_slice(&24u32.to_le_bytes());
    version[8..12].copy_from_slice(&1u32.to_le_bytes());
    version[12..16].copy_from_slice(&(11u32 << 16).to_le_bytes());
    header_only.bytes.extend_from_slice(&version);
    assert_eq!(refusal(&header_only), MachoError::NoEntryPoint);

    let text = whole.segment("__TEXT");
    let header_end = long(whole.header_end());
    let filesize = whole.le64(text + 48);
    for entry in [0, header_end - 1, filesize, filesize + 4096, u64::MAX] {
        let mut image = intel();
        image.set_le64(image.command(LC_MAIN) + 8, entry);
        assert_eq!(refusal(&image), MachoError::NoEntryPoint, "{entry}");
    }
    let mut at_the_edge = intel();
    at_the_edge.set_le64(at_the_edge.command(LC_MAIN) + 8, header_end);
    assert!(check_at_11(&at_the_edge, MachoArch::X86_64).is_ok());

    let entry = whole.le64(whole.command(LC_MAIN) + 8);
    let mut short_vm = intel();
    short_vm.set_le64(text + 32, entry);
    assert_eq!(refusal(&short_vm), MachoError::NoEntryPoint);

    let mut not_executable = intel();
    not_executable.set_le32(text + 60, 1);
    assert_eq!(refusal(&not_executable), MachoError::NoEntryPoint);

    let mut no_main = intel();
    no_main.retag(LC_MAIN, LC_SOURCE_VERSION);
    assert_eq!(refusal(&no_main), MachoError::NoEntryPoint);
}

#[test]
fn the_text_segment_and_the_dynamic_linker_must_be_exactly_as_the_profile_says() {
    let mut shifted = intel();
    let text = shifted.segment("__TEXT");
    shifted.set_le64(text + 40, 4096);
    commands_refusal(&shifted, "file offset 0");

    let mut second_text = intel();
    let data = second_text.segment("__DATA");
    second_text.set(data + 8, b"__TEXT\0");
    assert_eq!(
        refusal(&second_text),
        MachoError::Duplicate {
            what: "__TEXT segment"
        }
    );

    let mut second_main = intel();
    let main = second_main.command(LC_MAIN);
    let copy = second_main.bytes[main..main + 24].to_vec();
    second_main.push_command(&copy);
    assert_eq!(
        refusal(&second_main),
        MachoError::Duplicate { what: "LC_MAIN" }
    );

    let mut no_linker = intel();
    no_linker.retag(LC_LOAD_DYLINKER, LC_SOURCE_VERSION);
    commands_refusal(&no_linker, "no LC_LOAD_DYLINKER");

    let mut other_linker = intel();
    let path = other_linker.command(LC_LOAD_DYLINKER) + 12;
    other_linker.set(path, b"/usr/lib/dylx");
    commands_refusal(&other_linker, "not /usr/lib/dyld");

    let mut unterminated = intel();
    let linker = unterminated.command(LC_LOAD_DYLINKER);
    let end = linker + wide(unterminated.le32(linker + 4));
    unterminated.set(linker + 12, &vec![b'a'; end - linker - 12]);
    commands_refusal(&unterminated, "NUL-terminated");
}

#[test]
fn malformed_command_tables_are_refused_before_anything_is_trusted() {
    for size in [0, 4, 12] {
        let mut image = intel();
        let at = image.command(LC_SOURCE_VERSION) + 4;
        image.set_le32(at, size);
        commands_refusal(&image, "not a multiple of 8");
    }
    let mut fewer = intel();
    fewer.set_le32(16, fewer.le32(16) - 1);
    commands_refusal(&fewer, "sizeofcmds");
    let mut padded = intel();
    padded.set_le32(20, padded.le32(20) + 8);
    commands_refusal(&padded, "sizeofcmds");
    let mut short_table = intel();
    short_table.set_le32(20, short_table.le32(20) - 8);
    commands_refusal(&short_table, "outside the command table");
    let mut main = intel();
    main.set_le32(main.command(LC_MAIN) + 4, 16);
    commands_refusal(&main, "LC_MAIN");
    let mut sections = intel();
    sections.set_le32(sections.segment("__TEXT") + 64, 1000);
    commands_refusal(&sections, "LC_SEGMENT_64");
    let mut build = intel();
    build.set_le32(build.command(LC_BUILD_VERSION) + 20, 9);
    commands_refusal(&build, "LC_BUILD_VERSION");
}

#[test]
fn a_segment_outside_the_file_is_refused_without_overflow() {
    for (filesize, fileoff) in [(u64::MAX, 0), (1 << 40, 0), (1, u64::MAX)] {
        let mut image = intel();
        let text = image.segment("__TEXT");
        image.set_le64(text + 48, filesize);
        image.set_le64(text + 40, fileoff);
        assert_eq!(
            refusal(&image),
            MachoError::Truncated { what: "a segment" },
            "{filesize} {fileoff}"
        );
    }
}
