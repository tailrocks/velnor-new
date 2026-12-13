// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use super::{MachoArch, Minos};
use crate::error::CiError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachoError {
    NotMacho {
        magic: u32,
    },
    Fat,
    Architecture {
        found: String,
        expected: MachoArch,
    },
    NotExecutable {
        file_type: u32,
    },
    Platform {
        platform: u32,
    },
    NoEntryPoint,
    LegacyVersionCommand,
    HostVersion,
    LoadCommands {
        reason: String,
    },
    Duplicate {
        what: &'static str,
    },
    Unsigned,
    SignatureMalformed {
        reason: String,
    },
    SignatureUnsupported {
        reason: String,
    },
    HashType {
        hash_type: u8,
    },
    PageCount {
        found: u64,
        expected: u64,
        limit: u64,
    },
    PageHash {
        page: u64,
    },
    NoMinos,
    TooNew {
        found: Minos,
        max: Minos,
    },
    Truncated {
        what: &'static str,
    },
}

impl fmt::Display for MachoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotMacho { magic } => write!(
                f,
                "not a thin 64-bit little-endian Mach-O file (magic {magic:#010x})"
            ),
            Self::Fat => f.write_str(
                "universal (fat) Mach-O files are not supported; build one architecture per archive",
            ),
            Self::Architecture { found, expected } => {
                write!(f, "the Mach-O architecture is {found}, expected {expected}")
            }
            Self::NotExecutable { file_type } => write!(
                f,
                "the Mach-O is not an executable (file type {file_type}, expected 2)"
            ),
            Self::Platform { platform } => {
                write!(f, "the Mach-O targets platform {platform}, expected macOS (1)")
            }
            Self::NoEntryPoint => f.write_str("the Mach-O has no entry point in an executable segment"),
            Self::LegacyVersionCommand => {
                f.write_str("the Mach-O declares a legacy non-macOS minimum version command")
            }
            Self::HostVersion => f.write_str("cannot read the macOS host version"),
            Self::LoadCommands { reason } => {
                write!(f, "the Mach-O load commands are malformed: {reason}")
            }
            Self::Duplicate { what } => write!(f, "the Mach-O has more than one {what}"),
            Self::Unsigned => f.write_str(
                "the Mach-O has no embedded code signature, which arm64 macOS requires; the linker did not sign it",
            ),
            Self::SignatureMalformed { reason } => {
                write!(f, "the code signature is malformed: {reason}")
            }
            Self::SignatureUnsupported { reason } => {
                write!(f, "the code signature layout is not supported: {reason}")
            }
            Self::HashType { hash_type } => write!(
                f,
                "the code directory uses hash type {hash_type}; only SHA-256 (2) is supported"
            ),
            Self::PageCount {
                found,
                expected,
                limit,
            } => write!(
                f,
                "the code directory covers {found} pages, expected {expected} for a signed length of {limit} bytes"
            ),
            Self::PageHash { page } => write!(
                f,
                "the code directory hash of page {page} does not match the file; the binary was modified after it was signed"
            ),
            Self::NoMinos => f.write_str("the Mach-O declares no minimum macOS version"),
            Self::TooNew { found, max } => write!(
                f,
                "the Mach-O requires macOS {found} or newer, above the deployment target {max}"
            ),
            Self::Truncated { what } => write!(f, "the Mach-O file is truncated at {what}"),
        }
    }
}

impl std::error::Error for MachoError {}

impl From<MachoError> for CiError {
    fn from(error: MachoError) -> Self {
        Self::new(error.to_string())
    }
}
