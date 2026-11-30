// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt;

use velnor_release::MacosVersion;

use crate::error::CiError;

mod signature;
mod structure;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum MachoArch {
    #[value(name = "arm64")]
    Arm64,
    #[value(name = "x86_64")]
    X86_64,
}

impl fmt::Display for MachoArch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Arm64 => "arm64",
            Self::X86_64 => "x86_64",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Minos {
    major: u16,
    minor: u8,
    patch: u8,
}

impl Minos {
    fn encoded(value: u32) -> Self {
        let [patch, minor, major_low, major_high] = value.to_le_bytes();
        Self {
            major: u16::from_le_bytes([major_low, major_high]),
            minor,
            patch,
        }
    }
}

impl fmt::Display for Minos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.major, self.minor)?;
        if self.patch != 0 {
            write!(f, ".{}", self.patch)?;
        }
        Ok(())
    }
}

pub fn parse_minos(text: &str) -> Result<Minos, CiError> {
    let version = MacosVersion::parse(text).ok_or_else(|| {
        CiError::new(
            "deployment target must be an ASCII MAJOR.MINOR version with major at least 10",
        )
    })?;
    Ok(Minos {
        major: version.major,
        minor: version.minor,
        patch: 0,
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expectation {
    pub arch: MachoArch,
    pub max_minos: Minos,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub arch: MachoArch,
    pub minos: Minos,
    pub signed_pages: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MachoError {
    Magic(u32),
    Fat,
    Architecture {
        found: MachoArch,
        expected: MachoArch,
    },
    UnsupportedArchitecture(u32),
    FileType(u32),
    Platform(u32),
    EntryPoint,
    LegacyPlatform,
    HostVersion,
    LoadCommands(&'static str),
    Duplicate(&'static str),
    MissingSignature,
    SignatureMalformed(&'static str),
    SignatureUnsupported(&'static str),
    HashType(u8),
    PageCount {
        found: u32,
        expected: u32,
        limit: u32,
    },
    PageHash(u32),
    MissingVersion,
    DeploymentTarget {
        found: Minos,
        max: Minos,
    },
    Truncated(&'static str),
}

impl fmt::Display for MachoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Magic(magic) => write!(f, "not a thin 64-bit little-endian Mach-O file (magic {magic:#010x})"),
            Self::Fat => f.write_str("universal (fat) Mach-O files are not supported; build one architecture per archive"),
            Self::Architecture { found, expected } => write!(f, "the Mach-O architecture is {found}, expected {expected}"),
            Self::UnsupportedArchitecture(cpu) => write!(f, "the Mach-O has an unsupported architecture ({cpu:#010x})"),
            Self::FileType(n) => write!(f, "the Mach-O is not an executable (file type {n}, expected 2)"),
            Self::Platform(n) => write!(f, "the Mach-O targets platform {n}, expected macOS (1)"),
            Self::EntryPoint => f.write_str("the Mach-O has no entry point in an executable segment"),
            Self::LegacyPlatform => f.write_str("the Mach-O declares a legacy non-macOS minimum version command"),
            Self::HostVersion => f.write_str("cannot read the macOS host version"),
            Self::LoadCommands(reason) => write!(f, "the Mach-O load commands are malformed: {reason}"),
            Self::Duplicate(what) => write!(f, "the Mach-O has more than one {what}"),
            Self::MissingSignature => f.write_str("the Mach-O has no embedded code signature, which arm64 macOS requires; the linker did not sign it"),
            Self::SignatureMalformed(reason) => write!(f, "the code signature is malformed: {reason}"),
            Self::SignatureUnsupported(reason) => write!(f, "the code signature layout is not supported: {reason}"),
            Self::HashType(n) => write!(f, "the code directory uses hash type {n}; only SHA-256 (2) is supported"),
            Self::PageCount { found, expected, limit } => write!(f, "the code directory covers {found} pages, expected {expected} for a signed length of {limit} bytes"),
            Self::PageHash(page) => write!(f, "the code directory hash of page {page} does not match the file; the binary was modified after it was signed"),
            Self::MissingVersion => f.write_str("the Mach-O declares no minimum macOS version"),
            Self::DeploymentTarget { found, max } => write!(f, "the Mach-O requires macOS {found} or newer, above the deployment target {max}"),
            Self::Truncated(what) => write!(f, "the Mach-O file is truncated at {what}"),
        }
    }
}

impl std::error::Error for MachoError {}

pub fn check(bytes: &[u8], expect: &Expectation) -> Result<Report, MachoError> {
    let parsed = structure::parse(bytes, *expect)?;
    let signed_pages = parsed
        .signature
        .map(|bounds| signature::verify(bytes, bounds, parsed.arch, parsed.load_end))
        .transpose()?;
    Ok(Report {
        arch: parsed.arch,
        minos: parsed.minos,
        signed_pages,
    })
}

pub fn host_runnable(
    arch: MachoArch,
    minos: Minos,
    host_arch: &str,
    host_version: &str,
) -> Result<bool, MachoError> {
    let host_arch = match host_arch {
        "arm64" => MachoArch::Arm64,
        "x86_64" => MachoArch::X86_64,
        _ => return Err(MachoError::HostVersion),
    };
    let mut parts = host_version.split('.');
    let component = |part: &str| {
        if part.is_empty() || !part.bytes().all(|byte| byte.is_ascii_digit()) {
            return None;
        }
        Some(part.bytes().fold(0u32, |value, byte| {
            value
                .saturating_mul(10)
                .saturating_add(u32::from(byte - b'0'))
        }))
    };
    let major = parts
        .next()
        .and_then(component)
        .ok_or(MachoError::HostVersion)?;
    let host_minor = parts
        .next()
        .and_then(component)
        .ok_or(MachoError::HostVersion)?;
    let patch = parts
        .next()
        .map_or(Some(0), component)
        .ok_or(MachoError::HostVersion)?;
    if parts.next().is_some() {
        return Err(MachoError::HostVersion);
    }
    Ok(host_arch == arch
        && (major, host_minor, patch)
            >= (
                u32::from(minos.major),
                u32::from(minos.minor),
                u32::from(minos.patch),
            ))
}
