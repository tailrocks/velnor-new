// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::refuse;
use crate::cli_image::ImageVerifyPinnedArgs;
use crate::error::CiError;
use crate::image_candidate::hashing::sha256_hex;
use std::io::{Cursor, Read};

const MAX_BINARY: u64 = 512 * 1024 * 1024;

pub fn binary(
    args: &ImageVerifyPinnedArgs,
    archive: &[u8],
    expected_size: u64,
) -> Result<Vec<u8>, CiError> {
    if archive.len() as u64 != expected_size || sha256_hex(archive) != args.archive_sha256 {
        return Err(refuse(
            "downloaded archive does not match the pinned digest and size",
        ));
    }
    let invalid = || refuse("artifact ZIP is invalid");
    let mut zip = zip::ZipArchive::new(Cursor::new(archive)).map_err(|_| invalid())?;
    zip.validate_header_consistency().map_err(|_| invalid())?;
    if zip.len() != 1 {
        return Err(invalid());
    }
    let file = zip.by_index(0).map_err(|_| invalid())?;
    if file.name_raw() != args.binary.as_bytes()
        || !file.is_file()
        || file.is_symlink()
        || !file
            .unix_mode()
            .is_some_and(|mode| mode & 0o170000 == 0o100000)
        || file.enclosed_name().is_none()
        || file.encrypted()
        || file.size() > MAX_BINARY
        || file.size() == 0
        || file.compressed_size() > expected_size
    {
        return Err(invalid());
    }
    let size = usize::try_from(file.size()).map_err(|_| invalid())?;
    let mut bytes = Vec::with_capacity(size);
    file.take((size + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|_| invalid())?;
    if bytes.len() != size || sha256_hex(&bytes) != args.binary_sha256 {
        return Err(refuse("binary does not match its pinned digest"));
    }
    Ok(bytes)
}
