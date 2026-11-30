// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{MachoError, bytes_at, command_u32, exact_size, u64_at};

pub(super) struct TextSegment {
    vmaddr: u64,
    pub(super) fileoff: u64,
    pub(super) filesize: u64,
    pub(super) vmsize: u64,
    pub(super) executable: bool,
}

fn field(command: &[u8], offset: usize) -> Result<u64, MachoError> {
    u64_at(command, offset).ok_or(MachoError::LoadCommands("segment is too short"))
}

fn section(command: &[u8], index: usize, segment: &TextSegment) -> Result<(), MachoError> {
    let start = index
        .checked_mul(80)
        .and_then(|offset| 72usize.checked_add(offset))
        .ok_or(MachoError::LoadCommands("section offset overflows"))?;
    let section = bytes_at(command, start, 80)
        .ok_or(MachoError::LoadCommands("section exceeds segment command"))?;
    let addr = field(section, 32)?;
    let size = field(section, 40)?;
    let offset = u64::from(command_u32(section, 48)?);
    let flags = command_u32(section, 64)?;
    let relative = addr
        .checked_sub(segment.vmaddr)
        .ok_or(MachoError::LoadCommands("section starts before segment"))?;
    if relative
        .checked_add(size)
        .is_none_or(|end| end > segment.vmsize)
    {
        return Err(MachoError::LoadCommands(
            "section exceeds segment virtual range",
        ));
    }
    let section_type = flags & 0xff;
    let zero_fill = matches!(section_type, 1 | 0xc | 0x12);
    if !zero_fill && size != 0 {
        let end = offset
            .checked_add(size)
            .ok_or(MachoError::LoadCommands("section file range overflows"))?;
        let segment_end = segment
            .fileoff
            .checked_add(segment.filesize)
            .ok_or(MachoError::LoadCommands("segment file range overflows"))?;
        if offset < segment.fileoff || end > segment_end {
            return Err(MachoError::LoadCommands(
                "section exceeds segment file range",
            ));
        }
    }
    if flags & 0x8000_0400 != 0
        && (!segment.executable
            || zero_fill
            || segment.fileoff.checked_add(relative) != Some(offset))
    {
        return Err(MachoError::LoadCommands("invalid executable section"));
    }
    Ok(())
}

pub(super) fn parse(command: &[u8], file_len: usize) -> Result<Option<TextSegment>, MachoError> {
    let count = command_u32(command, 64)?;
    exact_size(command, 72, count, 80)?;
    let vmaddr = field(command, 24)?;
    let vmsize = field(command, 32)?;
    let fileoff = field(command, 40)?;
    let filesize = field(command, 48)?;
    let executable = command_u32(command, 60)? & 4 != 0;
    vmaddr
        .checked_add(vmsize)
        .ok_or(MachoError::LoadCommands("segment virtual range overflows"))?;
    let file_len =
        u64::try_from(file_len).map_err(|_| MachoError::LoadCommands("file size overflows"))?;
    if fileoff
        .checked_add(filesize)
        .is_none_or(|end| end > file_len)
    {
        return Err(MachoError::LoadCommands("segment exceeds file"));
    }
    let segment = TextSegment {
        vmaddr,
        fileoff,
        filesize,
        vmsize,
        executable,
    };
    let count =
        usize::try_from(count).map_err(|_| MachoError::LoadCommands("section count overflows"))?;
    for index in 0..count {
        section(command, index, &segment)?;
    }
    let name = bytes_at(command, 8, 16).ok_or(MachoError::LoadCommands("segment is too short"))?;
    if name == b"__TEXT\0\0\0\0\0\0\0\0\0\0" {
        Ok(Some(segment))
    } else {
        Ok(None)
    }
}
