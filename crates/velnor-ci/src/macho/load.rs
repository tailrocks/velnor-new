// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::region::{Fault, Region};
use super::{MachoError, Minos};

pub(super) const HEADER_SIZE: u64 = 32;
const LC_LOAD_DYLINKER: u32 = 0xe;
const LC_SEGMENT_64: u32 = 0x19;
const LC_CODE_SIGNATURE: u32 = 0x1d;
const LC_VERSION_MIN_MACOSX: u32 = 0x24;
const LC_VERSION_MIN_IPHONEOS: u32 = 0x25;
const LC_VERSION_MIN_TVOS: u32 = 0x2f;
const LC_VERSION_MIN_WATCHOS: u32 = 0x30;
const LC_BUILD_VERSION: u32 = 0x32;
const LC_MAIN: u32 = 0x8000_0028;
const PLATFORM_MACOS: u32 = 1;
const VM_PROT_EXECUTE: u32 = 4;
const DYLD_PATH: &[u8] = b"/usr/lib/dyld";
const COMMANDS: Fault = Fault::Commands("a command field lies outside the command table");

#[derive(Debug, Clone, Copy)]
pub(super) struct Segment {
    fileoff: u64,
    filesize: u64,
    vmsize: u64,
    initprot: u32,
}

#[derive(Debug, Default)]
pub(super) struct Commands {
    header_end: u64,
    version: Option<u32>,
    legacy: bool,
    text: Option<Segment>,
    entry: Option<u64>,
    dylinker: Option<bool>,
    pub(super) signature: Option<(u32, u32)>,
}

fn malformed(reason: impl Into<String>) -> MachoError {
    MachoError::LoadCommands {
        reason: reason.into(),
    }
}

fn exact(body: &Region<'_>, name: &str, size: u64) -> Result<(), MachoError> {
    if body.len() == size {
        Ok(())
    } else {
        Err(malformed(format!(
            "{name} is {} bytes, expected {size}",
            body.len()
        )))
    }
}

pub(super) fn walk(file: Region<'_>) -> Result<Commands, MachoError> {
    let count = file.le32(16)?;
    let size = u64::from(file.le32(20)?);
    let table = file.sub(HEADER_SIZE, size, COMMANDS)?;
    let mut commands = Commands {
        header_end: HEADER_SIZE + size,
        ..Commands::default()
    };
    let mut offset = 0u64;
    for _ in 0..count {
        let command = table.le32(offset)?;
        let length = u64::from(table.le32(offset + 4)?);
        if length < 8 || length % 8 != 0 {
            return Err(malformed(format!(
                "a command is {length} bytes, not a multiple of 8 and at least 8"
            )));
        }
        let body = table.sub(offset, length, COMMANDS)?;
        commands.absorb(command, body, file.len())?;
        offset += length;
    }
    if offset != size {
        return Err(malformed(format!(
            "the commands fill {offset} bytes, sizeofcmds is {size}"
        )));
    }
    Ok(commands)
}

impl Commands {
    fn absorb(&mut self, command: u32, body: Region<'_>, file_len: u64) -> Result<(), MachoError> {
        match command {
            LC_SEGMENT_64 => self.segment(&body, file_len),
            LC_MAIN => self.main(&body),
            LC_BUILD_VERSION => self.build_version(&body),
            LC_VERSION_MIN_MACOSX => {
                exact(&body, "LC_VERSION_MIN_MACOSX", 16)?;
                self.declare(body.le32(8)?)
            }
            LC_VERSION_MIN_IPHONEOS | LC_VERSION_MIN_TVOS | LC_VERSION_MIN_WATCHOS => {
                self.legacy = true;
                Ok(())
            }
            LC_CODE_SIGNATURE => {
                exact(&body, "LC_CODE_SIGNATURE", 16)?;
                replace(
                    &mut self.signature,
                    (body.le32(8)?, body.le32(12)?),
                    "LC_CODE_SIGNATURE",
                )
            }
            LC_LOAD_DYLINKER => self.dylinker(&body),
            _ => Ok(()),
        }
    }

    fn declare(&mut self, encoded: u32) -> Result<(), MachoError> {
        replace(&mut self.version, encoded, "macOS version declaration")
    }

    fn build_version(&mut self, body: &Region<'_>) -> Result<(), MachoError> {
        if body.len() < 24 {
            return Err(malformed(format!(
                "LC_BUILD_VERSION is {} bytes, expected at least 24",
                body.len()
            )));
        }
        exact(body, "LC_BUILD_VERSION", 24 + 8 * u64::from(body.le32(20)?))?;
        let platform = body.le32(8)?;
        if platform != PLATFORM_MACOS {
            return Err(MachoError::Platform { platform });
        }
        self.declare(body.le32(12)?)
    }

    fn main(&mut self, body: &Region<'_>) -> Result<(), MachoError> {
        exact(body, "LC_MAIN", 24)?;
        replace(&mut self.entry, body.le64(8)?, "LC_MAIN")
    }

    fn segment(&mut self, body: &Region<'_>, file_len: u64) -> Result<(), MachoError> {
        if body.len() < 72 {
            return Err(malformed(format!(
                "LC_SEGMENT_64 is {} bytes, expected at least 72",
                body.len()
            )));
        }
        exact(body, "LC_SEGMENT_64", 72 + 80 * u64::from(body.le32(64)?))?;
        let segment = Segment {
            fileoff: body.le64(40)?,
            filesize: body.le64(48)?,
            vmsize: body.le64(32)?,
            initprot: body.le32(60)?,
        };
        let inside = segment
            .fileoff
            .checked_add(segment.filesize)
            .is_some_and(|end| end <= file_len);
        if !inside {
            return Err(MachoError::Truncated { what: "a segment" });
        }
        let name = body.slice(8, 16)?;
        let name = name.split(|byte| *byte == 0).next().unwrap_or_default();
        if name == b"__TEXT" {
            replace(&mut self.text, segment, "__TEXT segment")?;
        }
        Ok(())
    }

    fn dylinker(&mut self, body: &Region<'_>) -> Result<(), MachoError> {
        if body.len() < 12 {
            return Err(malformed("LC_LOAD_DYLINKER is shorter than 12 bytes"));
        }
        let start = u64::from(body.le32(8)?);
        if start < 12 || start >= body.len() {
            return Err(malformed(
                "the dynamic linker path starts outside its command",
            ));
        }
        let path = body.slice(start, body.len() - start)?;
        let (path, terminated) = match path.iter().position(|byte| *byte == 0) {
            Some(end) => (path.get(..end).unwrap_or_default(), true),
            None => (path, false),
        };
        if !terminated {
            return Err(malformed("the dynamic linker path is not NUL-terminated"));
        }
        replace(&mut self.dylinker, path == DYLD_PATH, "LC_LOAD_DYLINKER")
    }

    pub(super) fn minos(&self) -> Result<Minos, MachoError> {
        if self.legacy {
            return Err(MachoError::LegacyVersionCommand);
        }
        self.version
            .map(Minos::from_encoded)
            .ok_or(MachoError::NoMinos)
    }

    pub(super) fn check_entry_point(&self) -> Result<(), MachoError> {
        let text = self
            .text
            .filter(|text| text.initprot & VM_PROT_EXECUTE != 0)
            .ok_or(MachoError::NoEntryPoint)?;
        if text.fileoff != 0 {
            return Err(malformed(
                "the __TEXT segment does not start at file offset 0",
            ));
        }
        let entry = self.entry.ok_or(MachoError::NoEntryPoint)?;
        let mapped = text.filesize.min(text.vmsize);
        let before_signature = self
            .signature
            .is_none_or(|(offset, _)| entry < u64::from(offset));
        if entry < self.header_end || entry >= mapped || !before_signature {
            return Err(MachoError::NoEntryPoint);
        }
        match self.dylinker {
            Some(true) => Ok(()),
            Some(false) => Err(malformed("the dynamic linker is not /usr/lib/dyld")),
            None => Err(malformed("the executable has no LC_LOAD_DYLINKER")),
        }
    }

    pub(super) fn header_end(&self) -> u64 {
        self.header_end
    }
}

fn replace<T>(slot: &mut Option<T>, value: T, what: &'static str) -> Result<(), MachoError> {
    match slot.replace(value) {
        Some(_) => Err(MachoError::Duplicate { what }),
        None => Ok(()),
    }
}
