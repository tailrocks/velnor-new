// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::world::TestResult;
use super::{fixture, zip_refusals::refused_before_signature};

const CENTRAL_FILE_HEADER_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
const ZIP64_EOCD_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x06, 0x06];
const MAX_ARCHIVE_ENTRIES: u64 = 2;
const MAX_INDEX_BYTES: u64 = 256 * 1024;
const MAX_BLOB_BYTES: u64 = 5_000 << 20;

#[test]
fn zip64_entry_count_above_bound_is_refused() -> TestResult {
    let f = fixture("handoff-zip64-entry-count-bound")?;
    let mut archive = zip64_archive();
    let end = find(&archive, ZIP64_EOCD_SIGNATURE);
    set_u64(&mut archive, end + 32, MAX_ARCHIVE_ENTRIES + 1);
    set_u64(&mut archive, end + 24, MAX_ARCHIVE_ENTRIES + 1);
    refused_before_signature(
        &f,
        archive,
        "the sealed copy zip has 3 entries; at most 2 are allowed",
    )
}

#[test]
fn zip64_directory_size_above_bound_is_refused() -> TestResult {
    let f = fixture("handoff-zip64-directory-size-bound")?;
    let mut archive = zip64_archive();
    let end = find(&archive, ZIP64_EOCD_SIGNATURE);
    set_u64(&mut archive, end + 40, MAX_INDEX_BYTES + 1);
    refused_before_signature(&f, archive, "the zip directory is larger than 262144 bytes")
}

#[test]
fn zip64_directory_offset_above_bound_is_refused() -> TestResult {
    let f = fixture("handoff-zip64-directory-offset-bound")?;
    let mut archive = zip64_archive();
    let end = find(&archive, ZIP64_EOCD_SIGNATURE);
    set_u64(
        &mut archive,
        end + 48,
        velnor_ci::handoff::MAX_COPY_BYTES + 1,
    );
    refused_before_signature(
        &f,
        archive,
        "the sealed copy zip directory offset exceeds the supported payload limit",
    )
}

#[test]
fn zip64_entry_size_above_payload_bound_is_refused() -> TestResult {
    let f = fixture("handoff-zip64-entry-size-bound")?;
    let mut archive = zip64_archive();
    let central = find(&archive, CENTRAL_FILE_HEADER_SIGNATURE);
    let name_length = usize::from(u16_at(&archive, central + 28));
    set_u64(
        &mut archive,
        central + 46 + name_length + 4,
        MAX_BLOB_BYTES + 1,
    );
    refused_before_signature(
        &f,
        archive,
        "the sealed copy zip entry exceeds the supported payload limit",
    )
}

#[test]
fn malformed_zip64_entry_extra_is_refused() -> TestResult {
    let f = fixture("handoff-malformed-zip64-entry-extra")?;
    let mut archive = zip64_archive();
    let central = find(&archive, CENTRAL_FILE_HEADER_SIGNATURE);
    let name_length = usize::from(u16_at(&archive, central + 28));
    let extra = central + 46 + name_length;
    archive[extra + 2..extra + 4].copy_from_slice(&15_u16.to_le_bytes());
    refused_before_signature(
        &f,
        archive,
        "the sealed copy zip has a malformed extra field",
    )
}

fn zip64_archive() -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut offsets = Vec::new();
    let names: [&[u8]; 2] = [b"sealed.bin", b"signature.bin"];
    for name in names {
        offsets.push(u32::try_from(bytes.len()).unwrap_or_else(|e| unreachable!("{e}")));
        bytes.extend_from_slice(&0x0403_4b50_u32.to_le_bytes());
        bytes.extend_from_slice(&45_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(
            &u16::try_from(name.len())
                .unwrap_or_else(|e| unreachable!("{e}"))
                .to_le_bytes(),
        );
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(name);
    }
    let directory_offset = bytes.len() as u64;
    for (name, offset) in names.into_iter().zip(offsets) {
        bytes.extend_from_slice(&CENTRAL_FILE_HEADER_SIGNATURE);
        bytes.extend_from_slice(&45_u16.to_le_bytes());
        bytes.extend_from_slice(&45_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(&u32::MAX.to_le_bytes());
        bytes.extend_from_slice(
            &u16::try_from(name.len())
                .unwrap_or_else(|e| unreachable!("{e}"))
                .to_le_bytes(),
        );
        bytes.extend_from_slice(&20_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u32.to_le_bytes());
        bytes.extend_from_slice(&offset.to_le_bytes());
        bytes.extend_from_slice(name);
        bytes.extend_from_slice(&1_u16.to_le_bytes());
        bytes.extend_from_slice(&16_u16.to_le_bytes());
        bytes.extend_from_slice(&0_u64.to_le_bytes());
        bytes.extend_from_slice(&0_u64.to_le_bytes());
    }
    let directory_size = bytes.len() as u64 - directory_offset;
    let zip64_offset = bytes.len() as u64;
    bytes.extend_from_slice(&ZIP64_EOCD_SIGNATURE);
    bytes.extend_from_slice(&44_u64.to_le_bytes());
    bytes.extend_from_slice(&45_u16.to_le_bytes());
    bytes.extend_from_slice(&45_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&2_u64.to_le_bytes());
    bytes.extend_from_slice(&2_u64.to_le_bytes());
    bytes.extend_from_slice(&directory_size.to_le_bytes());
    bytes.extend_from_slice(&directory_offset.to_le_bytes());
    bytes.extend_from_slice(&[0x50, 0x4b, 0x06, 0x07]);
    bytes.extend_from_slice(&0_u32.to_le_bytes());
    bytes.extend_from_slice(&zip64_offset.to_le_bytes());
    bytes.extend_from_slice(&1_u32.to_le_bytes());
    bytes.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06]);
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes.extend_from_slice(&u16::MAX.to_le_bytes());
    bytes.extend_from_slice(&u16::MAX.to_le_bytes());
    bytes.extend_from_slice(&u32::MAX.to_le_bytes());
    bytes.extend_from_slice(&u32::MAX.to_le_bytes());
    bytes.extend_from_slice(&0_u16.to_le_bytes());
    bytes
}

fn find(bytes: &[u8], signature: [u8; 4]) -> usize {
    bytes
        .windows(signature.len())
        .position(|window| window == signature)
        .unwrap_or_else(|| unreachable!("signature not found"))
}

fn set_u64(bytes: &mut [u8], offset: usize, value: u64) {
    bytes[offset..offset + 8].copy_from_slice(&value.to_le_bytes());
}

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}
