// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::{Expectation, MachoArch, MachoError, Minos};

mod segment;

const HEADER_SIZE: usize = 32;
const MAX_FILE_SIZE: usize = 512 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SignatureBounds {
    pub(super) offset: usize,
    pub(super) size: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Structure {
    pub(super) arch: MachoArch,
    pub(super) minos: Minos,
    pub(super) load_end: usize,
    pub(super) signature: Option<SignatureBounds>,
}

fn bytes_at(bytes: &[u8], offset: usize, size: usize) -> Option<&[u8]> {
    bytes.get(offset..offset.checked_add(size)?)
}

fn u32_at(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(
        bytes_at(bytes, offset, 4)?.try_into().ok()?,
    ))
}

fn u64_at(bytes: &[u8], offset: usize) -> Option<u64> {
    Some(u64::from_le_bytes(
        bytes_at(bytes, offset, 8)?.try_into().ok()?,
    ))
}

fn command_u32(command: &[u8], offset: usize) -> Result<u32, MachoError> {
    u32_at(command, offset).ok_or(MachoError::LoadCommands("command is too short"))
}

fn exact_size(command: &[u8], base: usize, count: u32, item: usize) -> Result<(), MachoError> {
    let count =
        usize::try_from(count).map_err(|_| MachoError::LoadCommands("command size overflows"))?;
    let size = count
        .checked_mul(item)
        .and_then(|n| base.checked_add(n))
        .ok_or(MachoError::LoadCommands("command size overflows"))?;
    if command.len() != size {
        return Err(MachoError::LoadCommands("incorrect command size"));
    }
    Ok(())
}

fn set_once<T>(slot: &mut Option<T>, value: T, name: &'static str) -> Result<(), MachoError> {
    if slot.replace(value).is_some() {
        return Err(MachoError::Duplicate(name));
    }
    Ok(())
}

fn dyld(command: &[u8]) -> Result<(), MachoError> {
    let offset = usize::try_from(command_u32(command, 8)?)
        .map_err(|_| MachoError::LoadCommands("invalid dynamic linker path"))?;
    if offset < 12 {
        return Err(MachoError::LoadCommands("invalid dynamic linker path"));
    }
    let path = command
        .get(offset..)
        .ok_or(MachoError::LoadCommands("invalid dynamic linker path"))?;
    let end = path
        .iter()
        .position(|byte| *byte == 0)
        .ok_or(MachoError::LoadCommands("unterminated dynamic linker path"))?;
    if path.get(..end) != Some(b"/usr/lib/dyld".as_slice()) {
        return Err(MachoError::LoadCommands("unsupported dynamic linker path"));
    }
    Ok(())
}

fn signature(command: &[u8], file_len: usize) -> Result<SignatureBounds, MachoError> {
    exact_size(command, 16, 0, 0)?;
    let offset = usize::try_from(command_u32(command, 8)?)
        .map_err(|_| MachoError::SignatureMalformed("invalid signature offset"))?;
    let size = usize::try_from(command_u32(command, 12)?)
        .map_err(|_| MachoError::SignatureMalformed("invalid signature size"))?;
    if offset.checked_add(size) != Some(file_len) {
        return Err(MachoError::SignatureMalformed(
            "signature does not end at the end of the file",
        ));
    }
    Ok(SignatureBounds { offset, size })
}

fn header(bytes: &[u8], expect: Expectation) -> Result<(MachoArch, u32, usize), MachoError> {
    if bytes.len() > MAX_FILE_SIZE {
        return Err(MachoError::LoadCommands("file exceeds the size limit"));
    }
    let magic = u32_at(bytes, 0).ok_or(MachoError::Truncated("magic"))?;
    if matches!(magic, 0xbeba_feca | 0xcafe_babe | 0xbfba_feca | 0xcafe_babf) {
        return Err(MachoError::Fat);
    }
    if magic != 0xfeed_facf {
        return Err(MachoError::Magic(magic));
    }
    if bytes.len() < HEADER_SIZE {
        return Err(MachoError::Truncated("header"));
    }
    let cpu = u32_at(bytes, 4).ok_or(MachoError::Truncated("header"))?;
    let arch = match cpu {
        0x0100_000c => MachoArch::Arm64,
        0x0100_0007 => MachoArch::X86_64,
        _ => return Err(MachoError::UnsupportedArchitecture(cpu)),
    };
    if arch != expect.arch {
        return Err(MachoError::Architecture {
            found: arch,
            expected: expect.arch,
        });
    }
    let filetype = u32_at(bytes, 12).ok_or(MachoError::Truncated("header"))?;
    if filetype != 2 {
        return Err(MachoError::FileType(filetype));
    }
    let ncmds = u32_at(bytes, 16).ok_or(MachoError::Truncated("header"))?;
    let commands_size = usize::try_from(u32_at(bytes, 20).ok_or(MachoError::Truncated("header"))?)
        .map_err(|_| MachoError::LoadCommands("load table size overflows"))?;
    let load_end = HEADER_SIZE
        .checked_add(commands_size)
        .ok_or(MachoError::LoadCommands("load table size overflows"))?;
    Ok((arch, ncmds, load_end))
}

#[derive(Default)]
struct Commands {
    text: Option<segment::TextSegment>,
    entry: Option<u64>,
    linker: Option<()>,
    version: Option<Minos>,
    code_signature: Option<SignatureBounds>,
}

impl Commands {
    fn add(&mut self, kind: u32, command: &[u8], file_len: usize) -> Result<(), MachoError> {
        match kind {
            0x19 => {
                if let Some(segment) = segment::parse(command, file_len)? {
                    set_once(&mut self.text, segment, "__TEXT segment")?;
                }
            }
            0x8000_0028 => {
                exact_size(command, 24, 0, 0)?;
                let entry =
                    u64_at(command, 8).ok_or(MachoError::LoadCommands("command is too short"))?;
                set_once(&mut self.entry, entry, "LC_MAIN command")?;
            }
            0xe => {
                dyld(command)?;
                set_once(&mut self.linker, (), "LC_LOAD_DYLINKER command")?;
            }
            0x32 => {
                let platform = command_u32(command, 8)?;
                let minos = command_u32(command, 12)?;
                let tools = command_u32(command, 20)?;
                exact_size(command, 24, tools, 8)?;
                if platform != 1 {
                    return Err(MachoError::Platform(platform));
                }
                set_once(
                    &mut self.version,
                    Minos::encoded(minos),
                    "minimum version command",
                )?;
            }
            0x24 => {
                exact_size(command, 16, 0, 0)?;
                set_once(
                    &mut self.version,
                    Minos::encoded(command_u32(command, 8)?),
                    "minimum version command",
                )?;
            }
            0x25 | 0x2f | 0x30 => return Err(MachoError::LegacyPlatform),
            0x1d => {
                let bounds = signature(command, file_len)?;
                set_once(&mut self.code_signature, bounds, "code signature command")?;
            }
            _ => {}
        }
        Ok(())
    }

    fn finish(
        self,
        arch: MachoArch,
        expect: Expectation,
        load_end: usize,
    ) -> Result<Structure, MachoError> {
        let minos = self.version.ok_or(MachoError::MissingVersion)?;
        if minos > expect.max_minos {
            return Err(MachoError::DeploymentTarget {
                found: minos,
                max: expect.max_minos,
            });
        }
        let text = self.text.ok_or(MachoError::EntryPoint)?;
        let entry = self.entry.ok_or(MachoError::EntryPoint)?;
        let load_end_u64 = u64::try_from(load_end).map_err(|_| MachoError::EntryPoint)?;
        if self.linker.is_none()
            || !text.executable
            || text.fileoff != 0
            || entry < load_end_u64
            || entry >= text.filesize.min(text.vmsize)
        {
            return Err(MachoError::EntryPoint);
        }
        if let Some(bounds) = self.code_signature {
            let start = u64::try_from(bounds.offset).map_err(|_| MachoError::EntryPoint)?;
            if entry >= start || start < load_end_u64 {
                return Err(MachoError::EntryPoint);
            }
        } else if arch == MachoArch::Arm64 {
            return Err(MachoError::MissingSignature);
        }
        Ok(Structure {
            arch,
            minos,
            load_end,
            signature: self.code_signature,
        })
    }
}

pub(super) fn parse(bytes: &[u8], expect: Expectation) -> Result<Structure, MachoError> {
    let (arch, ncmds, load_end) = header(bytes, expect)?;
    let table = bytes
        .get(HEADER_SIZE..load_end)
        .ok_or(MachoError::Truncated("load commands"))?;
    let mut offset = 0usize;
    let mut commands = Commands::default();
    for _ in 0..ncmds {
        let header = bytes_at(table, offset, 8).ok_or(MachoError::LoadCommands(
            "command header exceeds load table",
        ))?;
        let kind = command_u32(header, 0)?;
        let size = usize::try_from(command_u32(header, 4)?)
            .map_err(|_| MachoError::LoadCommands("command size overflows"))?;
        if size < 8 || size % 8 != 0 {
            return Err(MachoError::LoadCommands("invalid command size"));
        }
        let command = bytes_at(table, offset, size)
            .ok_or(MachoError::LoadCommands("command exceeds load table"))?;
        commands.add(kind, command, bytes.len())?;
        offset = offset
            .checked_add(size)
            .ok_or(MachoError::LoadCommands("command offset overflows"))?;
    }
    if offset != table.len() {
        return Err(MachoError::LoadCommands(
            "commands do not consume the load table",
        ));
    }
    commands.finish(arch, expect, load_end)
}
