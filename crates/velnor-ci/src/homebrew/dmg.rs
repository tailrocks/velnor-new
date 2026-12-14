// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::archive::{ArchiveError, Limits};
use super::plist::{MAX_PLIST_BYTES, PlistValue, parse_xml_plist};

const KOLY_LEN: usize = 512;
const KOLY_MAGIC: &[u8; 4] = b"koly";
const KOLY_VERSION: u32 = 4;
const MISH_MAGIC: &[u8; 4] = b"mish";
const MISH_VERSION: u32 = 1;
const MISH_HEADER_LEN: usize = 204;
const MISH_CHUNK_LEN: usize = 40;
const SECTOR_BYTES: u64 = 512;

fn be_u32(slice: &[u8], offset: usize) -> Result<u32, ArchiveError> {
    let bytes: [u8; 4] = slice
        .get(offset..offset + 4)
        .and_then(|s| s.try_into().ok())
        .ok_or(ArchiveError::InvalidDmg)?;
    Ok(u32::from_be_bytes(bytes))
}

fn be_u64(slice: &[u8], offset: usize) -> Result<u64, ArchiveError> {
    let bytes: [u8; 8] = slice
        .get(offset..offset + 8)
        .and_then(|s| s.try_into().ok())
        .ok_or(ArchiveError::InvalidDmg)?;
    Ok(u64::from_be_bytes(bytes))
}

#[derive(Clone, Copy)]
struct ForkRange {
    offset: u64,
    length: u64,
    end: u64,
}

impl ForkRange {
    fn checked(offset: u64, length: u64, limit: u64) -> Result<Self, ArchiveError> {
        let end = offset.checked_add(length).ok_or(ArchiveError::InvalidDmg)?;
        if end > limit {
            return Err(ArchiveError::InvalidDmg);
        }
        Ok(Self {
            offset,
            length,
            end,
        })
    }

    fn overlaps(self, other: Self) -> bool {
        self.length > 0 && other.length > 0 && self.offset < other.end && other.offset < self.end
    }
}

pub fn check_dmg(bytes: &[u8], limits: &Limits) -> Result<(), ArchiveError> {
    if bytes.len() as u64 > limits.download {
        return Err(ArchiveError::DownloadTooLarge);
    }
    let trailer_start = bytes
        .len()
        .checked_sub(KOLY_LEN)
        .ok_or(ArchiveError::InvalidDmg)?;
    let trailer = &bytes[trailer_start..];
    if trailer.get(..4) != Some(KOLY_MAGIC.as_slice()) {
        return Err(ArchiveError::InvalidDmg);
    }
    if be_u32(trailer, 4)? != KOLY_VERSION
        || be_u32(trailer, 8)? != u32::try_from(KOLY_LEN).map_err(|_| ArchiveError::InvalidDmg)?
    {
        return Err(ArchiveError::InvalidDmg);
    }
    let body_end = trailer_start as u64;
    let data = ForkRange::checked(be_u64(trailer, 24)?, be_u64(trailer, 32)?, body_end)?;
    let rsrc = ForkRange::checked(be_u64(trailer, 40)?, be_u64(trailer, 48)?, body_end)?;
    let xml = ForkRange::checked(be_u64(trailer, 216)?, be_u64(trailer, 224)?, body_end)?;
    if xml.length == 0 || xml.length > MAX_PLIST_BYTES as u64 {
        return Err(ArchiveError::InvalidDmg);
    }
    if data.overlaps(rsrc) || data.overlaps(xml) || rsrc.overlaps(xml) {
        return Err(ArchiveError::InvalidDmg);
    }
    let xml_start = usize::try_from(xml.offset).map_err(|_| ArchiveError::InvalidDmg)?;
    let xml_end = usize::try_from(xml.end).map_err(|_| ArchiveError::InvalidDmg)?;
    let plist =
        parse_xml_plist(&bytes[xml_start..xml_end]).map_err(|_| ArchiveError::InvalidDmg)?;
    let entries = match plist.get("resource-fork") {
        Some(PlistValue::Dict(rsrc_dict)) => match rsrc_dict.get("blkx") {
            Some(PlistValue::Array(items)) if !items.is_empty() => items,
            _ => return Err(ArchiveError::InvalidDmg),
        },
        _ => return Err(ArchiveError::InvalidDmg),
    };
    let mut total_sectors = 0_u64;
    let mut total_chunk_sectors = 0_u64;
    for item in entries {
        let mish = match item {
            PlistValue::Dict(dict) => match dict.get("Data") {
                Some(PlistValue::Data(raw)) => raw.as_slice(),
                _ => return Err(ArchiveError::InvalidDmg),
            },
            PlistValue::Data(raw) => raw.as_slice(),
            _ => return Err(ArchiveError::InvalidDmg),
        };
        validate_mish(
            mish,
            data.length,
            limits.expanded,
            &mut total_sectors,
            &mut total_chunk_sectors,
        )?;
    }
    Ok(())
}

fn validate_mish(
    mish: &[u8],
    data_fork_length: u64,
    expanded_limit: u64,
    total_sectors: &mut u64,
    total_chunk_sectors: &mut u64,
) -> Result<(), ArchiveError> {
    if mish.len() < MISH_HEADER_LEN || mish.get(..4) != Some(MISH_MAGIC.as_slice()) {
        return Err(ArchiveError::InvalidDmg);
    }
    if be_u32(mish, 4)? != MISH_VERSION {
        return Err(ArchiveError::InvalidDmg);
    }
    let table_sectors = be_u64(mish, 16)?;
    let data_offset = be_u64(mish, 24)?;
    let chunk_count = usize::try_from(be_u32(mish, 200)?).map_err(|_| ArchiveError::InvalidDmg)?;
    let expected_len = chunk_count
        .checked_mul(MISH_CHUNK_LEN)
        .and_then(|bytes| MISH_HEADER_LEN.checked_add(bytes))
        .ok_or(ArchiveError::InvalidDmg)?;
    if chunk_count == 0 || mish.len() != expected_len {
        return Err(ArchiveError::InvalidDmg);
    }
    *total_sectors = total_sectors
        .checked_add(table_sectors)
        .ok_or(ArchiveError::ExpandedTooLarge)?;
    let declared_uncompressed = total_sectors
        .checked_mul(SECTOR_BYTES)
        .ok_or(ArchiveError::ExpandedTooLarge)?;
    if declared_uncompressed > expanded_limit {
        return Err(ArchiveError::ExpandedTooLarge);
    }
    for index in 0..chunk_count {
        let chunk = &mish[MISH_HEADER_LEN + index * MISH_CHUNK_LEN..][..MISH_CHUNK_LEN];
        let chunk_sectors = be_u64(chunk, 16)?;
        *total_chunk_sectors = total_chunk_sectors
            .checked_add(chunk_sectors)
            .ok_or(ArchiveError::ExpandedTooLarge)?;
        if total_chunk_sectors
            .checked_mul(SECTOR_BYTES)
            .is_none_or(|bytes| bytes > expanded_limit)
        {
            return Err(ArchiveError::ExpandedTooLarge);
        }
        let comp_offset = be_u64(chunk, 24)?;
        let comp_length = be_u64(chunk, 32)?;
        let local_end = comp_offset
            .checked_add(comp_length)
            .ok_or(ArchiveError::InvalidDmg)?;
        let abs_end = data_offset
            .checked_add(local_end)
            .ok_or(ArchiveError::InvalidDmg)?;
        if abs_end > data_fork_length {
            return Err(ArchiveError::InvalidDmg);
        }
    }
    Ok(())
}
