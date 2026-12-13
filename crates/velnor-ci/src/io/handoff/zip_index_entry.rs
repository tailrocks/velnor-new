// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use crate::error::CiError;
use crate::handoff::{MAX_BLOB_BYTES, MAX_COPY_BYTES};

use super::{ZIP64_EXTRA_ID, u16_at, u32_at};

pub(super) fn validate_zip64_extra(extra: &[u8], header: &[u8]) -> Result<(), CiError> {
    let mut position = 0;
    let mut zip64 = None;
    while position < extra.len() {
        if extra.len() - position < 4 {
            return Err(CiError::new(
                "the sealed copy zip has a malformed extra field",
            ));
        }
        let id = u16_at(extra, position);
        let length = usize::from(u16_at(extra, position + 2));
        position += 4;
        let end = position
            .checked_add(length)
            .filter(|end| *end <= extra.len())
            .ok_or_else(|| CiError::new("the sealed copy zip has a malformed extra field"))?;
        if id == ZIP64_EXTRA_ID && zip64.replace(&extra[position..end]).is_some() {
            return Err(CiError::new(
                "the sealed copy zip has duplicate ZIP64 extra fields",
            ));
        }
        position = end;
    }
    let uncompressed = u32_at(header, 24);
    let compressed = u32_at(header, 20);
    let local_offset = u32_at(header, 42);
    let disk = u16_at(header, 34);
    if disk != 0 && disk != u16::MAX {
        return Err(CiError::new("the sealed copy zip is multi-disk"));
    }
    let needs_zip64 = uncompressed == u32::MAX
        || compressed == u32::MAX
        || local_offset == u32::MAX
        || disk == u16::MAX;
    let Some(values) = zip64 else {
        if needs_zip64 {
            return Err(CiError::new(
                "the sealed copy zip is missing a required ZIP64 extra field",
            ));
        }
        if u64::from(local_offset) > MAX_COPY_BYTES {
            return Err(CiError::new(
                "the sealed copy zip entry offset exceeds the supported payload limit",
            ));
        }
        return validate_entry_sizes(u64::from(uncompressed), u64::from(compressed));
    };
    let mut cursor = 0;
    let uncompressed = zip64_u64(values, &mut cursor, uncompressed == u32::MAX)?
        .unwrap_or(u64::from(uncompressed));
    let compressed =
        zip64_u64(values, &mut cursor, compressed == u32::MAX)?.unwrap_or(u64::from(compressed));
    if local_offset == u32::MAX {
        let offset = zip64_u64(values, &mut cursor, true)?.unwrap_or(u64::MAX);
        if offset > MAX_COPY_BYTES {
            return Err(CiError::new(
                "the sealed copy zip entry offset exceeds the supported payload limit",
            ));
        }
    } else if u64::from(local_offset) > MAX_COPY_BYTES {
        return Err(CiError::new(
            "the sealed copy zip entry offset exceeds the supported payload limit",
        ));
    }
    if disk == u16::MAX {
        let disk = zip64_u32(values, &mut cursor)?;
        if disk != 0 {
            return Err(CiError::new("the sealed copy zip is multi-disk"));
        }
    }
    if cursor != values.len() {
        return Err(CiError::new(
            "the sealed copy zip has a malformed ZIP64 extra field",
        ));
    }
    validate_entry_sizes(uncompressed, compressed)
}

fn zip64_u64(values: &[u8], cursor: &mut usize, required: bool) -> Result<Option<u64>, CiError> {
    if !required {
        return Ok(None);
    }
    let end = cursor
        .checked_add(8)
        .filter(|end| *end <= values.len())
        .ok_or_else(|| CiError::new("the sealed copy zip has a malformed ZIP64 extra field"))?;
    let value = u64::from_le_bytes(
        values[*cursor..end]
            .try_into()
            .map_err(|_| CiError::new("the sealed copy zip has a malformed ZIP64 extra field"))?,
    );
    *cursor = end;
    Ok(Some(value))
}

fn zip64_u32(values: &[u8], cursor: &mut usize) -> Result<u32, CiError> {
    let end = cursor
        .checked_add(4)
        .filter(|end| *end <= values.len())
        .ok_or_else(|| CiError::new("the sealed copy zip has a malformed ZIP64 extra field"))?;
    let value = u32::from_le_bytes(
        values[*cursor..end]
            .try_into()
            .map_err(|_| CiError::new("the sealed copy zip has a malformed ZIP64 extra field"))?,
    );
    *cursor = end;
    Ok(value)
}

fn validate_entry_sizes(uncompressed: u64, compressed: u64) -> Result<(), CiError> {
    if uncompressed > MAX_BLOB_BYTES || compressed > MAX_BLOB_BYTES {
        return Err(CiError::new(
            "the sealed copy zip entry exceeds the supported payload limit",
        ));
    }
    Ok(())
}
