// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::ReleaseTarget;

const MAGIC: [u8; 4] = [0x7f, b'E', b'L', b'F'];
const LITTLE_ENDIAN: u8 = 1;
const MACHINE_OFFSET: usize = 18;
const HEADER_LENGTH: usize = 20;
const X86_64: u16 = 0x3e;
const AARCH64: u16 = 0xb7;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ElfError {
    NotElf,
    Machine { found: u16 },
}

pub(super) fn check(bytes: &[u8], target: ReleaseTarget) -> Result<(), ElfError> {
    if bytes.len() < HEADER_LENGTH || bytes[..4] != MAGIC || bytes[5] != LITTLE_ENDIAN {
        return Err(ElfError::NotElf);
    }
    let found = u16::from_le_bytes([bytes[MACHINE_OFFSET], bytes[MACHINE_OFFSET + 1]]);
    let expected = match target {
        ReleaseTarget::LinuxX64 => X86_64,
        ReleaseTarget::LinuxArm64 => AARCH64,
        ReleaseTarget::MacosArm64 | ReleaseTarget::MacosX64 => return Ok(()),
    };
    if found == expected {
        Ok(())
    } else {
        Err(ElfError::Machine { found })
    }
}
