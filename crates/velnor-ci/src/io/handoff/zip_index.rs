// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::Cell;
use std::io::{Read, Seek, SeekFrom};

use super::MAX_ARCHIVE_ENTRIES;
use crate::error::CiError;
use crate::handoff::MAX_COPY_BYTES;

#[path = "zip_index_entry.rs"]
mod entry;
use entry::validate_zip64_extra;

pub(super) const MAX_INDEX_BYTES: u64 = 256 * 1024;
const EOCD_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x05, 0x06];
const CENTRAL_FILE_HEADER_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
const ZIP64_EOCD_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x06, 0x06];
const ZIP64_LOCATOR_SIGNATURE: [u8; 4] = [0x50, 0x4b, 0x06, 0x07];
const ZIP64_EXTRA_ID: u16 = 0x0001;
const EOCD_LENGTH: usize = 22;
const CENTRAL_HEADER_LENGTH: usize = 46;
const ZIP64_LOCATOR_LENGTH: usize = 20;
const ZIP64_EOCD_MIN_BYTES: usize = 56;
const ZIP64_EOCD_MIN_LENGTH: u64 = ZIP64_EOCD_MIN_BYTES as u64;
const ZIP64_EOCD_HEADER_LENGTH: u64 = 12;
const MAX_EOCD_SEARCH: usize = EOCD_LENGTH + u16::MAX as usize;

pub(super) struct IndexBudget<'a, R> {
    pub(super) inner: R,
    pub(super) left: &'a Cell<u64>,
    pub(super) exceeded: &'a Cell<bool>,
}

impl<R: Read> Read for IndexBudget<'_, R> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if buf.is_empty() {
            return self.inner.read(buf);
        }
        let left = self.left.get();
        if left == 0 {
            self.exceeded.set(true);
            return Err(std::io::Error::other("the zip index budget is exhausted"));
        }
        let allowed = usize::try_from(left).unwrap_or(usize::MAX).min(buf.len());
        let read = self.inner.read(&mut buf[..allowed])?;
        self.left.set(left - read as u64);
        Ok(read)
    }
}

impl<R: Seek> Seek for IndexBudget<'_, R> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(to)
    }
}

struct Directory {
    entries: u64,
    size: u64,
    offset: u64,
    end_position: u64,
    extra_size: u64,
}

pub(super) fn check_archive_directory<R: Read + Seek>(
    archive: &mut IndexBudget<'_, R>,
) -> Result<(), CiError> {
    let length = archive
        .seek(SeekFrom::End(0))
        .map_err(|e| inspect_error(&e))?;
    let tail_length = usize::try_from(length.min((MAX_EOCD_SEARCH + ZIP64_LOCATOR_LENGTH) as u64))
        .map_err(|_| invalid_eocd())?;
    let tail_start = length - tail_length as u64;
    archive
        .seek(SeekFrom::Start(tail_start))
        .map_err(|e| inspect_error(&e))?;
    let mut tail = vec![0; tail_length];
    archive
        .read_exact(&mut tail)
        .map_err(|e| inspect_error(&e))?;
    let eocd = locate_eocd(&tail)?;
    let eocd_position = tail_start + eocd as u64;
    let record = &tail[eocd..eocd + EOCD_LENGTH];
    let directory = directory_from_records(archive, &tail, tail_start, eocd_position, record)?;
    validate_directory_bounds(&directory)?;
    validate_directory_entries(archive, &directory)
}

fn locate_eocd(tail: &[u8]) -> Result<usize, CiError> {
    if tail.len() < EOCD_LENGTH {
        return Err(invalid_eocd());
    }
    let search_start = tail.len().saturating_sub(MAX_EOCD_SEARCH);
    let candidates: Vec<usize> = (search_start..=tail.len() - EOCD_LENGTH)
        .filter(|&position| {
            tail.get(position..position + 4) == Some(EOCD_SIGNATURE.as_slice())
                && u16_at(tail, position + 20) as usize + position + EOCD_LENGTH == tail.len()
        })
        .collect();
    let [position] = candidates.as_slice() else {
        return Err(CiError::new(
            "the sealed copy has no unique end-of-central-directory record",
        ));
    };
    if u16_at(tail, position + 20) != 0 {
        return Err(CiError::new(
            "the sealed copy zip has a non-empty end-of-central-directory comment",
        ));
    }
    Ok(*position)
}

fn directory_from_records<R: Read + Seek>(
    archive: &mut R,
    tail: &[u8],
    tail_start: u64,
    eocd_position: u64,
    record: &[u8],
) -> Result<Directory, CiError> {
    let classic = ClassicDirectory::parse(record);
    let eocd_tail = usize::try_from(eocd_position - tail_start).map_err(|_| invalid_eocd())?;
    let has_locator = eocd_tail >= ZIP64_LOCATOR_LENGTH
        && tail.get(eocd_tail - ZIP64_LOCATOR_LENGTH..eocd_tail - ZIP64_LOCATOR_LENGTH + 4)
            == Some(ZIP64_LOCATOR_SIGNATURE.as_slice());
    if has_locator {
        let start = eocd_tail - ZIP64_LOCATOR_LENGTH;
        read_zip64_directory(archive, tail_start + start as u64, &classic)
    } else {
        if classic.has_sentinel() {
            return Err(CiError::new(
                "the sealed copy zip has ZIP64 fields without a ZIP64 locator",
            ));
        }
        if classic.disk != 0 || classic.start_disk != 0 || classic.disk_entries != classic.entries {
            return Err(CiError::new("the sealed copy zip is multi-disk"));
        }
        Ok(Directory {
            entries: u64::from(classic.entries),
            size: u64::from(classic.size),
            offset: u64::from(classic.offset),
            end_position: eocd_position,
            extra_size: 0,
        })
    }
}

struct ClassicDirectory {
    disk: u16,
    start_disk: u16,
    disk_entries: u16,
    entries: u16,
    size: u32,
    offset: u32,
}

impl ClassicDirectory {
    fn parse(record: &[u8]) -> Self {
        Self {
            disk: u16_at(record, 4),
            start_disk: u16_at(record, 6),
            disk_entries: u16_at(record, 8),
            entries: u16_at(record, 10),
            size: u32_at(record, 12),
            offset: u32_at(record, 16),
        }
    }

    fn has_sentinel(&self) -> bool {
        self.disk_entries == u16::MAX
            || self.entries == u16::MAX
            || self.size == u32::MAX
            || self.offset == u32::MAX
    }
}

fn read_zip64_directory<R: Read + Seek>(
    archive: &mut R,
    locator_position: u64,
    classic: &ClassicDirectory,
) -> Result<Directory, CiError> {
    let mut locator = [0; ZIP64_LOCATOR_LENGTH];
    archive
        .seek(SeekFrom::Start(locator_position))
        .map_err(|e| inspect_error(&e))?;
    archive
        .read_exact(&mut locator)
        .map_err(|e| inspect_error(&e))?;
    let disk = u32_at(&locator, 4);
    let offset = u64_at(&locator, 8);
    let disks = u32_at(&locator, 16);
    if disk != 0 || disks != 1 || offset > MAX_COPY_BYTES {
        return Err(CiError::new(
            "the sealed copy zip has invalid ZIP64 locator values",
        ));
    }
    archive
        .seek(SeekFrom::Start(offset))
        .map_err(|e| inspect_error(&e))?;
    let mut header = [0; ZIP64_EOCD_MIN_BYTES];
    archive
        .read_exact(&mut header)
        .map_err(|e| inspect_error(&e))?;
    if header[..4] != ZIP64_EOCD_SIGNATURE {
        return Err(CiError::new(
            "the sealed copy zip has an invalid ZIP64 end record",
        ));
    }
    let record_size = u64_at(&header, 4);
    let record_end = offset
        .checked_add(12)
        .and_then(|start| start.checked_add(record_size))
        .ok_or_else(|| CiError::new("the sealed copy zip has invalid ZIP64 end record bounds"))?;
    let metadata_size = record_size
        .checked_add(ZIP64_EOCD_HEADER_LENGTH)
        .and_then(|size| size.checked_add(ZIP64_LOCATOR_LENGTH as u64))
        .ok_or_else(|| CiError::new("the sealed copy zip has invalid ZIP64 metadata bounds"))?;
    if !(ZIP64_EOCD_MIN_LENGTH - 12..=MAX_INDEX_BYTES).contains(&record_size)
        || metadata_size > MAX_INDEX_BYTES
        || record_end != locator_position
    {
        return Err(CiError::new(
            "the sealed copy zip has invalid ZIP64 end record bounds",
        ));
    }
    let disk = u32_at(&header, 16);
    let start_disk = u32_at(&header, 20);
    let disk_entries = u64_at(&header, 24);
    let entries = u64_at(&header, 32);
    let size = u64_at(&header, 40);
    let directory_offset = u64_at(&header, 48);
    if disk != 0 || start_disk != 0 || disk_entries != entries {
        return Err(CiError::new("the sealed copy zip is multi-disk"));
    }
    if classic.disk != 0
        || classic.start_disk != 0
        || (classic.disk_entries != u16::MAX && u64::from(classic.disk_entries) != disk_entries)
        || (classic.entries != u16::MAX && u64::from(classic.entries) != entries)
        || (classic.size != u32::MAX && u64::from(classic.size) != size)
        || (classic.offset != u32::MAX && u64::from(classic.offset) != directory_offset)
    {
        return Err(CiError::new(
            "the sealed copy zip has inconsistent ZIP64 directory values",
        ));
    }
    Ok(Directory {
        entries,
        size,
        offset: directory_offset,
        end_position: offset,
        extra_size: metadata_size,
    })
}

fn validate_directory_bounds(directory: &Directory) -> Result<(), CiError> {
    if directory.entries > MAX_ARCHIVE_ENTRIES as u64 {
        return Err(CiError::new(format!(
            "the sealed copy zip has {} entries; at most {MAX_ARCHIVE_ENTRIES} are allowed",
            directory.entries
        )));
    }
    if directory.size > MAX_INDEX_BYTES
        || directory.extra_size > MAX_INDEX_BYTES
        || directory
            .size
            .checked_add(directory.extra_size)
            .is_none_or(|size| size > MAX_INDEX_BYTES)
    {
        return Err(CiError::new(format!(
            "the zip directory is larger than {MAX_INDEX_BYTES} bytes"
        )));
    }
    if directory.offset > MAX_COPY_BYTES {
        return Err(CiError::new(
            "the sealed copy zip directory offset exceeds the supported payload limit",
        ));
    }
    let end = directory
        .offset
        .checked_add(directory.size)
        .ok_or_else(|| CiError::new("the sealed copy zip has invalid directory bounds"))?;
    if end > directory.end_position {
        return Err(CiError::new(
            "the sealed copy zip directory extends past the end-of-central-directory record",
        ));
    }
    Ok(())
}

fn validate_directory_entries<R: Read + Seek>(
    archive: &mut R,
    directory: &Directory,
) -> Result<(), CiError> {
    archive
        .seek(SeekFrom::Start(directory.offset))
        .map_err(|e| inspect_error(&e))?;
    let mut consumed = 0_u64;
    for _ in 0..directory.entries {
        let mut header = [0; CENTRAL_HEADER_LENGTH];
        archive
            .read_exact(&mut header)
            .map_err(|e| inspect_error(&e))?;
        if header[..4] != CENTRAL_FILE_HEADER_SIGNATURE {
            return Err(CiError::new(
                "the sealed copy zip directory does not start with a central-file header",
            ));
        }
        let name_length = usize::from(u16_at(&header, 28));
        let extra_length = usize::from(u16_at(&header, 30));
        let comment_length = usize::from(u16_at(&header, 32));
        let record_length = CENTRAL_HEADER_LENGTH
            .checked_add(name_length)
            .and_then(|length| length.checked_add(extra_length))
            .and_then(|length| length.checked_add(comment_length))
            .ok_or_else(|| {
                CiError::new("the sealed copy zip has invalid directory entry bounds")
            })?;
        consumed = consumed.checked_add(record_length as u64).ok_or_else(|| {
            CiError::new("the sealed copy zip has invalid directory entry bounds")
        })?;
        if consumed > directory.size {
            return Err(CiError::new(
                "the sealed copy zip directory has invalid entry bounds",
            ));
        }
        let mut extra = vec![0; extra_length];
        archive
            .seek(SeekFrom::Current(i64::try_from(name_length).map_err(
                |_| CiError::new("the sealed copy zip directory has invalid entry bounds"),
            )?))
            .map_err(|e| inspect_error(&e))?;
        archive
            .read_exact(&mut extra)
            .map_err(|e| inspect_error(&e))?;
        archive
            .seek(SeekFrom::Current(i64::try_from(comment_length).map_err(
                |_| CiError::new("the sealed copy zip directory has invalid entry bounds"),
            )?))
            .map_err(|e| inspect_error(&e))?;
        validate_zip64_extra(&extra, &header)?;
    }
    if consumed != directory.size {
        return Err(CiError::new(
            "the sealed copy zip directory size does not match its entries",
        ));
    }
    Ok(())
}

fn u16_at(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn u32_at(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap_or([0; 4]))
}

fn u64_at(bytes: &[u8], offset: usize) -> u64 {
    u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap_or([0; 8]))
}

fn inspect_error(error: &std::io::Error) -> CiError {
    CiError::new(format!("cannot inspect the sealed copy zip: {error}"))
}

fn invalid_eocd() -> CiError {
    CiError::new("the sealed copy has no valid end-of-central-directory record")
}
