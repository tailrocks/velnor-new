// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fs::File;
use std::io::{Read as _, Seek as _, SeekFrom};
use std::path::{Path, PathBuf};

use flate2::read::ZlibDecoder;

use super::{MAX_OBJECT, Object};

const MAX_DELTA_DEPTH: usize = 32;
const PACK_IDX_MAGIC: [u8; 4] = [0xff, b't', b'O', b'c'];
const PACK_IDX_HEADER: usize = 8 + 1024;

fn be_u32(bytes: &[u8], at: usize) -> Option<u32> {
    let slice: [u8; 4] = bytes.get(at..at + 4)?.try_into().ok()?;
    Some(u32::from_be_bytes(slice))
}

fn be_u64(bytes: &[u8], at: usize) -> Option<u64> {
    let slice: [u8; 8] = bytes.get(at..at + 8)?.try_into().ok()?;
    Some(u64::from_be_bytes(slice))
}

fn idx_offset(idx: &[u8], oid: &[u8; 20]) -> Option<u64> {
    if idx.len() < PACK_IDX_HEADER || idx.get(..4)? != PACK_IDX_MAGIC || be_u32(idx, 4)? != 2 {
        return None;
    }
    let count = usize::try_from(be_u32(idx, PACK_IDX_HEADER - 4)?).ok()?;
    let names_start = PACK_IDX_HEADER;
    let names_end = names_start.checked_add(count.checked_mul(20)?)?;
    let crc_end = names_end.checked_add(count.checked_mul(4)?)?;
    let offsets_end = crc_end.checked_add(count.checked_mul(4)?)?;
    if idx.len() < offsets_end {
        return None;
    }
    let first = usize::from(oid[0]);
    let fanout = |index: usize| -> Option<usize> {
        let at = PACK_IDX_HEADER - 1024 + index * 4;
        usize::try_from(be_u32(idx, at)?).ok()
    };
    let low = if first == 0 { 0 } else { fanout(first - 1)? };
    let high = fanout(first)?;
    if high > count || low > high {
        return None;
    }
    let (mut left, mut right) = (low, high);
    while left < right {
        let middle = left + (right - left) / 2;
        let at = names_start + middle * 20;
        match idx.get(at..at + 20)?.cmp(&oid[..]) {
            std::cmp::Ordering::Equal => {
                let stored = be_u32(idx, crc_end + middle * 4)?;
                if stored & 0x8000_0000 == 0 {
                    return Some(u64::from(stored));
                }
                let large = usize::try_from(stored & 0x7fff_ffff).ok()?;
                return be_u64(idx, offsets_end + large * 8);
            }
            std::cmp::Ordering::Less => left = middle + 1,
            std::cmp::Ordering::Greater => right = middle,
        }
    }
    None
}

pub(super) struct Packs {
    entries: Vec<(PathBuf, Vec<u8>)>,
}

impl Packs {
    pub(super) fn load(mirror: &Path) -> Self {
        let mut entries = Vec::new();
        let directory = mirror.join("objects/pack");
        let Ok(listing) = std::fs::read_dir(&directory) else {
            return Self { entries };
        };
        for entry in listing.flatten() {
            let path = entry.path();
            if path.extension().is_none_or(|extension| extension != "idx") {
                continue;
            }
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            entries.push((path.with_extension("pack"), bytes));
        }
        Self { entries }
    }

    pub(super) fn location(&self, oid: &[u8; 20]) -> Option<(PathBuf, u64)> {
        for (pack, bytes) in &self.entries {
            let Some(offset) = idx_offset(bytes, oid) else {
                continue;
            };
            if std::fs::metadata(pack).is_ok_and(|meta| meta.is_file() && meta.len() > offset) {
                return Some((pack.clone(), offset));
            }
        }
        None
    }
}

pub(super) fn pack_location(mirror: &Path, oid: &[u8; 20]) -> Option<(PathBuf, u64)> {
    Packs::load(mirror).location(oid)
}

fn read_varint(data: &[u8], at: &mut usize) -> Option<u64> {
    let mut value = 0_u64;
    let mut shift = 0_u32;
    loop {
        let byte = *data.get(*at)?;
        *at += 1;
        value |= u64::from(byte & 0x7f).checked_shl(shift)?;
        if byte & 0x80 == 0 {
            return Some(value);
        }
        shift += 7;
        if shift > 63 {
            return None;
        }
    }
}

fn apply_delta(base: &[u8], delta: &[u8]) -> Option<Vec<u8>> {
    let mut at = 0;
    let base_size = read_varint(delta, &mut at)?;
    if base_size != u64::try_from(base.len()).ok()? {
        return None;
    }
    let target_size = usize::try_from(read_varint(delta, &mut at)?).ok()?;
    if u64::try_from(target_size).ok()? > MAX_OBJECT {
        return None;
    }
    let mut out = Vec::with_capacity(target_size);
    while at < delta.len() {
        let command = delta[at];
        at += 1;
        if command & 0x80 != 0 {
            let mut offset = 0_usize;
            let mut size = 0_usize;
            for (bit, shift) in [(0x01, 0), (0x02, 8), (0x04, 16), (0x08, 24)] {
                if command & bit != 0 {
                    let byte = *delta.get(at)?;
                    at += 1;
                    offset |= usize::from(byte) << shift;
                }
            }
            for (bit, shift) in [(0x10, 0), (0x20, 8), (0x40, 16)] {
                if command & bit != 0 {
                    let byte = *delta.get(at)?;
                    at += 1;
                    size |= usize::from(byte) << shift;
                }
            }
            if size == 0 {
                size = 0x1_0000;
            }
            let end = offset.checked_add(size)?;
            if out.len().checked_add(size)? > target_size {
                return None;
            }
            out.extend_from_slice(base.get(offset..end)?);
        } else if command != 0 {
            let length = usize::from(command);
            if out.len().checked_add(length)? > target_size {
                return None;
            }
            out.extend_from_slice(delta.get(at..at.checked_add(length)?)?);
            at += length;
        } else {
            return None;
        }
    }
    (out.len() == target_size).then_some(out)
}

pub(super) fn read_pack_at(
    pack: &Path,
    offset: u64,
    mirror: &Path,
    packs: Option<&Packs>,
    depth: usize,
) -> Option<Object> {
    if depth > MAX_DELTA_DEPTH {
        return None;
    }
    let mut file = File::open(pack).ok()?;
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut byte = [0_u8; 1];
    file.read_exact(&mut byte).ok()?;
    let first = byte[0];
    let kind_code = (first >> 4) & 7;
    let mut size = u64::from(first & 0x0f);
    let mut shift = 4_u32;
    while byte[0] & 0x80 != 0 {
        file.read_exact(&mut byte).ok()?;
        size |= u64::from(byte[0] & 0x7f).checked_shl(shift)?;
        shift += 7;
        if shift > 60 {
            return None;
        }
    }
    let mut base_offset = None;
    let mut base_oid = None;
    if kind_code == 6 {
        file.read_exact(&mut byte).ok()?;
        let mut value = u64::from(byte[0] & 0x7f);
        while byte[0] & 0x80 != 0 {
            file.read_exact(&mut byte).ok()?;
            value = (value.checked_add(1)? << 7) | u64::from(byte[0] & 0x7f);
        }
        base_offset = Some(offset.checked_sub(value)?);
    } else if kind_code == 7 {
        let mut oid = [0_u8; 20];
        file.read_exact(&mut oid).ok()?;
        base_oid = Some(oid);
    }
    let limit = size.saturating_mul(4).saturating_add(4096).min(MAX_OBJECT);
    let mut decoder = ZlibDecoder::new(file).take(limit);
    let mut data = Vec::new();
    decoder.read_to_end(&mut data).ok()?;
    let kind = match kind_code {
        1 => Some("commit"),
        2 => Some("tree"),
        3 => Some("blob"),
        4 => Some("tag"),
        _ => None,
    };
    if let Some(kind) = kind {
        if u64::try_from(data.len()).ok()? != size {
            return None;
        }
        return Some(Object { kind, body: data });
    }
    if u64::try_from(data.len()).ok()? != size {
        return None;
    }
    let base = match (base_offset, base_oid) {
        (Some(base_offset), _) => read_pack_at(pack, base_offset, mirror, packs, depth + 1)?,
        (_, Some(oid)) => super::read_oid_in(mirror, &oid, packs)?,
        _ => return None,
    };
    let body = apply_delta(&base.body, &data)?;
    Some(Object {
        kind: base.kind,
        body,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delta_application_checks_its_sizes() {
        let base = b"hello world";
        let delta = [11_u8, 5, 0x91, 1, 5];
        assert_eq!(apply_delta(base, &delta), Some(b"ello ".to_vec()));
        assert_eq!(apply_delta(base, &[10_u8, 5, 0x90, 0, 1]), None);
    }
}
