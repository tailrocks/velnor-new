// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::MachoError;

#[derive(Debug, Clone, Copy)]
pub(super) enum Fault {
    Truncated(&'static str),
    Commands(&'static str),
    Signature(&'static str),
}

impl Fault {
    fn error(self) -> MachoError {
        match self {
            Self::Truncated(what) => MachoError::Truncated { what },
            Self::Commands(reason) => MachoError::LoadCommands {
                reason: reason.to_owned(),
            },
            Self::Signature(reason) => MachoError::SignatureMalformed {
                reason: reason.to_owned(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Region<'a> {
    data: &'a [u8],
    fault: Fault,
}

impl<'a> Region<'a> {
    pub(super) fn new(data: &'a [u8], fault: Fault) -> Self {
        Self { data, fault }
    }

    pub(super) fn len(&self) -> u64 {
        self.data.len() as u64
    }

    pub(super) fn slice(&self, offset: u64, length: u64) -> Result<&'a [u8], MachoError> {
        let start = usize::try_from(offset).ok();
        let end = offset
            .checked_add(length)
            .and_then(|end| usize::try_from(end).ok());
        start
            .zip(end)
            .and_then(|(start, end)| self.data.get(start..end))
            .ok_or_else(|| self.fault.error())
    }

    pub(super) fn sub(&self, offset: u64, length: u64, fault: Fault) -> Result<Self, MachoError> {
        Ok(Self::new(self.slice(offset, length)?, fault))
    }

    pub(super) fn array<const N: usize>(&self, offset: u64) -> Result<[u8; N], MachoError> {
        self.slice(offset, N as u64)?
            .try_into()
            .map_err(|_| self.fault.error())
    }

    pub(super) fn byte(&self, offset: u64) -> Result<u8, MachoError> {
        self.array(offset).map(u8::from_le_bytes)
    }

    pub(super) fn le32(&self, offset: u64) -> Result<u32, MachoError> {
        self.array(offset).map(u32::from_le_bytes)
    }

    pub(super) fn le64(&self, offset: u64) -> Result<u64, MachoError> {
        self.array(offset).map(u64::from_le_bytes)
    }

    pub(super) fn be32(&self, offset: u64) -> Result<u32, MachoError> {
        self.array(offset).map(u32::from_be_bytes)
    }

    pub(super) fn be64(&self, offset: u64) -> Result<u64, MachoError> {
        self.array(offset).map(u64::from_be_bytes)
    }
}
