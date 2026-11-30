// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{MachoArch, MachoError, structure::SignatureBounds};

mod directory;

const MALFORMED: MachoError = MachoError::SignatureMalformed("invalid blob bounds");

fn region(bytes: &[u8], offset: usize, len: usize) -> Result<&[u8], MachoError> {
    bytes
        .get(offset..offset.checked_add(len).ok_or(MALFORMED.clone())?)
        .ok_or(MALFORMED)
}

fn word(bytes: &[u8], offset: usize) -> Result<u32, MachoError> {
    let value = region(bytes, offset, 4)?
        .try_into()
        .map_err(|_| MALFORMED)?;
    Ok(u32::from_be_bytes(value))
}

fn number(value: u32) -> Result<usize, MachoError> {
    usize::try_from(value).map_err(|_| MALFORMED)
}

fn requirements(blob: &[u8]) -> Result<(), MachoError> {
    let count = number(word(blob, 8)?)?;
    if count > 5 {
        return Err(MachoError::SignatureUnsupported(
            "unsupported requirements layout",
        ));
    }
    let index_end = count
        .checked_mul(8)
        .and_then(|size| 12usize.checked_add(size))
        .ok_or(MALFORMED)?;
    region(blob, 0, index_end)?;
    let mut entries = Vec::new();
    for index in 0..count {
        let position = index
            .checked_mul(8)
            .and_then(|n| 12usize.checked_add(n))
            .ok_or(MALFORMED)?;
        let slot = word(blob, position)?;
        let start = number(word(blob, position.checked_add(4).ok_or(MALFORMED)?)?)?;
        if !(1..=5).contains(&slot) {
            return Err(MachoError::SignatureUnsupported(
                "unsupported requirement slot",
            ));
        }
        if entries.iter().any(|(other, _, _)| *other == slot) || start < index_end {
            return Err(MALFORMED);
        }
        if word(blob, start)? != 0xfade_0c00 {
            return Err(MachoError::SignatureMalformed(
                "incorrect requirement magic",
            ));
        }
        let length = number(word(blob, start.checked_add(4).ok_or(MALFORMED)?)?)?;
        if length < 12 {
            return Err(MALFORMED);
        }
        region(blob, start, length)?;
        let end = start.checked_add(length).ok_or(MALFORMED)?;
        if entries
            .iter()
            .any(|(_, other_start, other_end)| *other_start < end && start < *other_end)
        {
            return Err(MALFORMED);
        }
        entries.push((slot, start, end));
    }
    Ok(())
}

struct Child<'a> {
    slot: u32,
    start: usize,
    bytes: &'a [u8],
}

fn children(blob: &[u8]) -> Result<Vec<Child<'_>>, MachoError> {
    let count = number(word(blob, 8)?)?;
    let index_end = count
        .checked_mul(8)
        .and_then(|size| 12usize.checked_add(size))
        .ok_or(MALFORMED)?;
    region(blob, 0, index_end)?;
    let mut result: Vec<Child<'_>> = Vec::new();
    for index in 0..count {
        let pos = index
            .checked_mul(8)
            .and_then(|n| 12usize.checked_add(n))
            .ok_or(MALFORMED)?;
        let slot = word(blob, pos)?;
        let start = number(word(blob, pos.checked_add(4).ok_or(MALFORMED)?)?)?;
        if result.iter().any(|child| child.slot == slot) {
            return Err(MachoError::SignatureMalformed("duplicate child slot"));
        }
        if start < index_end {
            return Err(MALFORMED);
        }
        let magic = word(blob, start)?;
        let length = number(word(blob, start.checked_add(4).ok_or(MALFORMED)?)?)?;
        if length < 8 {
            return Err(MALFORMED);
        }
        let data = region(blob, start, length)?;
        let end = start.checked_add(length).ok_or(MALFORMED)?;
        if result
            .iter()
            .any(|child| child.start < end && start < child.start.saturating_add(child.bytes.len()))
        {
            return Err(MachoError::SignatureMalformed("overlapping children"));
        }
        let expected = match slot {
            0 => 0xfade_0c02,
            2 => 0xfade_0c01,
            0x10000 => 0xfade_0b01,
            _ => return Err(MachoError::SignatureUnsupported("unsupported child slot")),
        };
        if magic != expected {
            return Err(MachoError::SignatureMalformed("incorrect child magic"));
        }
        if slot == 0x10000 && length != 8 {
            return Err(MachoError::SignatureUnsupported("nonempty CMS wrapper"));
        }
        if slot == 2 {
            requirements(data)?;
        }
        result.push(Child {
            slot,
            start,
            bytes: data,
        });
    }
    Ok(result)
}

pub(super) fn verify(
    bytes: &[u8],
    bounds: SignatureBounds,
    arch: MachoArch,
    load_end: usize,
) -> Result<u32, MachoError> {
    let signature = region(bytes, bounds.offset, bounds.size)?;
    if word(signature, 0)? != 0xfade_0cc0 {
        return Err(MachoError::SignatureMalformed("incorrect SuperBlob magic"));
    }
    let length = number(word(signature, 4)?)?;
    if length < 12 {
        return Err(MALFORMED);
    }
    let blob = region(signature, 0, length)?;
    let children = children(blob)?;
    let directory = children
        .iter()
        .find(|child| child.slot == 0)
        .ok_or(MachoError::SignatureMalformed("missing CodeDirectory"))?;
    let requirements = children
        .iter()
        .find(|child| child.slot == 2)
        .map(|child| child.bytes);
    directory::verify(
        bytes,
        bounds.offset,
        arch,
        load_end,
        directory.bytes,
        requirements,
    )
}
