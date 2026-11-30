// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{
    ARM64, Error, X64, ZIG_INTEL, command, expect, fixture, le32, le64, macho, put_le32, put_le64,
    reject, size, text_segment,
};

#[test]
fn header_and_version_rejections() {
    let data = fixture(ZIG_INTEL);
    assert_eq!(
        macho::check(&data, &expect(ARM64, "11.0")),
        Err(Error::Architecture {
            found: X64,
            expected: ARM64
        })
    );
    let err = macho::check(&data, &expect(X64, "10.15"))
        .err()
        .unwrap_or_else(|| unreachable!());
    assert_eq!(
        err.to_string(),
        "the Mach-O requires macOS 11.0 or newer, above the deployment target 10.15"
    );
    let mut bytes = data.clone();
    let version = command(&bytes, 0x32);
    put_le32(&mut bytes, version + 12, 0x000b_0001);
    assert_eq!(
        macho::check(&bytes, &expect(X64, "11.0"))
            .err()
            .unwrap_or_else(|| unreachable!())
            .to_string(),
        "the Mach-O requires macOS 11.0.1 or newer, above the deployment target 11.0"
    );
    reject(&data[..2], X64, Error::Truncated("magic"));
    reject(b"text", X64, Error::Magic(u32::from_le_bytes(*b"text")));
    for (offset, value, error) in [
        (0, 0xcafe_babe, Error::Fat),
        (12, 6, Error::FileType(6)),
        (version + 8, 2, Error::Platform(2)),
    ] {
        let mut bytes = data.clone();
        put_le32(&mut bytes, offset, value);
        reject(&bytes, X64, error);
    }
    let mut bytes = data.clone();
    let other = command(&bytes, 0xe);
    put_le32(&mut bytes, other, 0x25);
    reject(&bytes, X64, Error::LegacyPlatform);
    let mut bytes = data.clone();
    let other = command(&bytes, 0xe);
    let version_bytes = bytes[version..version + 24].to_vec();
    bytes[other..other + 24].copy_from_slice(&version_bytes);
    put_le32(&mut bytes, other + 4, 32);
    put_le32(&mut bytes, other + 20, 1);
    reject(&bytes, X64, Error::Duplicate("minimum version command"));
}

#[test]
fn load_commands_and_entry_point_are_bounded() {
    let data = fixture(ZIG_INTEL);
    let mut header = data[..32].to_vec();
    header.extend_from_slice(&[0x24, 0, 0, 0, 16, 0, 0, 0, 0, 0, 11, 0, 0, 0, 11, 0]);
    put_le32(&mut header, 16, 1);
    put_le32(&mut header, 20, 16);
    reject(&header, X64, Error::EntryPoint);
    let mut alignment = data[..32].to_vec();
    alignment.extend_from_slice(&[0x1b, 0, 0, 0, 8, 0, 0, 0]);
    put_le32(&mut alignment, 16, 1);
    put_le32(&mut alignment, 20, 8);
    reject(&alignment, X64, Error::MissingVersion);
    alignment.push(0);
    put_le32(&mut alignment, 20, 9);
    put_le32(&mut alignment, 36, 9);
    reject(&alignment, X64, Error::LoadCommands("invalid command size"));
    let mut bytes = data.clone();
    let count = le32(&bytes, 16);
    put_le32(&mut bytes, 16, count - 1);
    reject(
        &bytes,
        X64,
        Error::LoadCommands("commands do not consume the load table"),
    );
    let main = command(&data, 0x8000_0028);
    let text = text_segment(&data);
    let limit = le64(&data, text + 32).min(le64(&data, text + 48));
    let load_end = 32 + u64::from(le32(&data, 20));
    for entry in [limit, load_end - 1, u64::MAX] {
        let mut bytes = data.clone();
        put_le64(&mut bytes, main + 8, entry);
        reject(&bytes, X64, Error::EntryPoint);
    }
    let mut bytes = data.clone();
    let dyld = command(&bytes, 0xe);
    put_le32(&mut bytes, dyld, 0);
    reject(&bytes, X64, Error::EntryPoint);
    let mut bytes = data;
    put_le64(&mut bytes, text + 40, 1);
    for index in 0..size(u64::from(le32(&bytes, text + 64))) {
        let section = text + 72 + index * 80;
        let flags = le32(&bytes, section + 64) & 0xff;
        if !matches!(flags, 1 | 0xc | 0x12) && le64(&bytes, section + 40) != 0 {
            let offset = le32(&bytes, section + 48);
            put_le32(&mut bytes, section + 48, offset + 1);
        }
    }
    reject(&bytes, X64, Error::EntryPoint);
}
