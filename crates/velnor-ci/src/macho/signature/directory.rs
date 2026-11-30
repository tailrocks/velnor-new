// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use sha2::{Digest, Sha256};

use super::{MALFORMED, number, region, word};
use crate::macho::{MachoArch, MachoError};

const UNSUPPORTED: MachoError =
    MachoError::SignatureUnsupported("unsupported CodeDirectory layout");
const HASH_SIZE: usize = 32;

fn byte(bytes: &[u8], offset: usize) -> Result<u8, MachoError> {
    bytes.get(offset).copied().ok_or(MALFORMED)
}

fn check_string(
    directory: &[u8],
    offset: u32,
    minimum: usize,
    hashes: &Hashes<'_>,
) -> Result<(), MachoError> {
    let offset = number(offset)?;
    let length = directory
        .get(offset..)
        .ok_or(MALFORMED)?
        .iter()
        .position(|byte| *byte == 0)
        .ok_or(MALFORMED)?;
    let end = offset
        .checked_add(length)
        .and_then(|n| n.checked_add(1))
        .ok_or(MALFORMED)?;
    if offset < minimum || (offset < hashes.end && hashes.start < end) {
        return Err(MachoError::SignatureMalformed(
            "invalid CodeDirectory string",
        ));
    }
    Ok(())
}

fn header(directory: &[u8]) -> Result<usize, MachoError> {
    let version = word(directory, 8)?;
    if !(0x20001..=0x20600).contains(&version) {
        return Err(UNSUPPORTED);
    }
    let header_size = if version >= 0x20600 {
        108
    } else if version >= 0x20500 {
        96
    } else if version >= 0x20400 {
        88
    } else if version >= 0x20300 {
        64
    } else if version >= 0x20200 {
        52
    } else if version >= 0x20100 {
        48
    } else {
        44
    };
    region(directory, 0, header_size)?;
    if word(directory, 40)? != 0 || (version >= 0x20300 && word(directory, 52)? != 0) {
        return Err(MachoError::SignatureMalformed("nonzero reserved field"));
    }
    if word(directory, 12)? & 2 == 0 {
        return Err(MachoError::SignatureMalformed(
            "CodeDirectory is not ad-hoc",
        ));
    }
    if version >= 0x20100 && word(directory, 44)? != 0 {
        return Err(UNSUPPORTED);
    }
    if version >= 0x20300 && (word(directory, 56)? != 0 || word(directory, 60)? != 0) {
        return Err(UNSUPPORTED);
    }
    if version >= 0x20500 && word(directory, 92)? != 0 {
        return Err(UNSUPPORTED);
    }
    if version >= 0x20600 && (word(directory, 100)? != 0 || word(directory, 104)? != 0) {
        return Err(UNSUPPORTED);
    }
    Ok(header_size)
}

struct Hashes<'a> {
    start: usize,
    end: usize,
    special: &'a [u8],
    pages: &'a [u8],
    count: u32,
    limit: u32,
    page_size: usize,
}

fn hashes(
    directory: &[u8],
    signature_offset: usize,
    arch: MachoArch,
    load_end: usize,
    header_size: usize,
) -> Result<Hashes<'_>, MachoError> {
    let hash_type = byte(directory, 37)?;
    if hash_type != 2 {
        return Err(MachoError::HashType(hash_type));
    }
    if byte(directory, 36)? != 32 {
        return Err(UNSUPPORTED);
    }
    let shift = byte(directory, 39)?;
    if !matches!(
        (arch, shift),
        (MachoArch::X86_64, 12) | (MachoArch::Arm64, 12 | 14)
    ) {
        return Err(UNSUPPORTED);
    }
    let page_size = 1usize.checked_shl(u32::from(shift)).ok_or(UNSUPPORTED)?;
    let limit = word(directory, 32)?;
    let limit_usize = number(limit)?;
    if limit_usize != signature_offset || limit_usize < load_end {
        return Err(MachoError::SignatureMalformed("invalid signed length"));
    }
    let count = word(directory, 28)?;
    let expected_usize = limit_usize.checked_add(page_size - 1).ok_or(MALFORMED)? / page_size;
    let expected = u32::try_from(expected_usize).map_err(|_| MALFORMED)?;
    if count != expected {
        return Err(MachoError::PageCount {
            found: count,
            expected,
            limit,
        });
    }
    let hash_offset = number(word(directory, 16)?)?;
    let special_len = number(word(directory, 24)?)?
        .checked_mul(HASH_SIZE)
        .ok_or(MALFORMED)?;
    let special_start = hash_offset.checked_sub(special_len).ok_or(MALFORMED)?;
    if special_start < header_size {
        return Err(MALFORMED);
    }
    let pages_len = number(count)?.checked_mul(HASH_SIZE).ok_or(MALFORMED)?;
    let end = hash_offset.checked_add(pages_len).ok_or(MALFORMED)?;
    Ok(Hashes {
        start: special_start,
        end,
        special: region(directory, special_start, special_len)?,
        pages: region(directory, hash_offset, pages_len)?,
        count,
        limit,
        page_size,
    })
}

fn special_hashes(hashes: &Hashes<'_>, requirements: Option<&[u8]>) -> Result<(), MachoError> {
    let mut found_requirements = false;
    for (index, hash) in hashes.special.rchunks_exact(HASH_SIZE).enumerate() {
        let slot = index.checked_add(1).ok_or(MALFORMED)?;
        if hash.iter().all(|byte| *byte == 0) {
            continue;
        }
        if slot != 2 {
            return Err(MachoError::SignatureUnsupported("unsupported special slot"));
        }
        let blob =
            requirements.ok_or(MachoError::SignatureMalformed("missing requirements blob"))?;
        if Sha256::digest(blob).as_slice() != hash {
            return Err(MachoError::SignatureMalformed("special slot hash mismatch"));
        }
        found_requirements = true;
    }
    if requirements.is_some() && !found_requirements {
        return Err(MachoError::SignatureMalformed("missing requirements hash"));
    }
    Ok(())
}

pub(super) fn verify(
    bytes: &[u8],
    signature_offset: usize,
    arch: MachoArch,
    load_end: usize,
    directory: &[u8],
    requirements: Option<&[u8]>,
) -> Result<u32, MachoError> {
    let header_size = header(directory)?;
    let hashes = hashes(directory, signature_offset, arch, load_end, header_size)?;
    check_string(directory, word(directory, 20)?, header_size, &hashes)?;
    if word(directory, 8)? >= 0x20200 {
        let team = word(directory, 48)?;
        if team != 0 {
            check_string(directory, team, header_size, &hashes)?;
        }
    }
    special_hashes(&hashes, requirements)?;
    let signed = region(bytes, 0, number(hashes.limit)?)?;
    for (index, (page, expected)) in signed
        .chunks(hashes.page_size)
        .zip(hashes.pages.as_chunks::<HASH_SIZE>().0.iter())
        .enumerate()
    {
        if Sha256::digest(page).as_slice() != expected {
            return Err(MachoError::PageHash(
                u32::try_from(index).map_err(|_| MALFORMED)?,
            ));
        }
    }
    Ok(hashes.count)
}

#[cfg(test)]
mod tests {
    use super::verify;
    use crate::macho::{MachoArch, MachoError};

    fn le32(bytes: &[u8], offset: usize) -> usize {
        u32::from_le_bytes(
            bytes[offset..offset + 4]
                .try_into()
                .unwrap_or_else(|_| unreachable!()),
        ) as usize
    }

    fn be32(bytes: &[u8], offset: usize) -> usize {
        u32::from_be_bytes(
            bytes[offset..offset + 4]
                .try_into()
                .unwrap_or_else(|_| unreachable!()),
        ) as usize
    }

    #[test]
    fn requirements_digest_is_authenticated_independently_of_pages() {
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/it/data/macho/hello-x86_64-apple-darwin-codesign"
        ));
        let mut offset = 32;
        let command = (0..le32(bytes, 16))
            .find_map(|_| {
                let current = offset;
                offset += le32(bytes, current + 4);
                (le32(bytes, current) == 0x1d).then_some(current)
            })
            .unwrap_or_else(|| unreachable!());
        let signature = le32(bytes, command + 8);
        let load_end = 32 + le32(bytes, 20);
        let mut directory = None;
        let mut requirements = None;
        for index in 0..be32(bytes, signature + 8) {
            let entry = signature + 12 + index * 8;
            let start = signature + be32(bytes, entry + 4);
            let child = &bytes[start..start + be32(bytes, start + 4)];
            match be32(bytes, entry) {
                0 => directory = Some(child),
                2 => requirements = Some(child),
                _ => {}
            }
        }
        let directory = directory.unwrap_or_else(|| unreachable!());
        let requirements = requirements.unwrap_or_else(|| unreachable!());
        assert_eq!(
            verify(
                bytes,
                signature,
                MachoArch::X86_64,
                load_end,
                directory,
                Some(requirements)
            ),
            Ok(68)
        );
        let mut changed_directory = directory.to_vec();
        let digest = be32(directory, 16) - 64;
        changed_directory[digest] ^= 1;
        assert_eq!(
            verify(
                bytes,
                signature,
                MachoArch::X86_64,
                load_end,
                &changed_directory,
                Some(requirements)
            ),
            Err(MachoError::SignatureMalformed("special slot hash mismatch"))
        );
    }
}
