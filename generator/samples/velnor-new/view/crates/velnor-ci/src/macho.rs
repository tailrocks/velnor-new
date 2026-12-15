// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

mod directory;
mod error;
mod load;
mod region;
mod signature;

use std::fmt;

use velnor_release::MacosVersion;

pub use self::error::MachoError;
use self::region::{Fault, Region};
use crate::error::CiError;

const MAGIC: u32 = 0xfeed_facf;
const FAT_MAGIC: u32 = 0xcafe_babe;
const FAT_MAGIC_64: u32 = 0xcafe_babf;
const CPU_ARM64: u32 = 0x0100_000c;
const CPU_X86_64: u32 = 0x0100_0007;
const MH_EXECUTE: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub enum MachoArch {
    #[value(name = "arm64")]
    Arm64,
    #[value(name = "x86_64")]
    X86_64,
}

impl MachoArch {
    fn cpu_type(self) -> u32 {
        match self {
            Self::Arm64 => CPU_ARM64,
            Self::X86_64 => CPU_X86_64,
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "arm64" => Some(Self::Arm64),
            "x86_64" => Some(Self::X86_64),
            _ => None,
        }
    }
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
    fn from_encoded(encoded: u32) -> Self {
        let [major_high, major_low, minor, patch] = encoded.to_be_bytes();
        Self {
            major: u16::from_be_bytes([major_high, major_low]),
            minor,
            patch,
        }
    }
}

impl From<MacosVersion> for Minos {
    fn from(version: MacosVersion) -> Self {
        Self {
            major: version.major,
            minor: version.minor,
            patch: 0,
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
    MacosVersion::parse(text).map(Minos::from).ok_or_else(|| {
        CiError::new(
            "deployment target must be an ASCII MAJOR.MINOR version with major at least 10",
        )
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expectation {
    pub arch: MachoArch,
    pub max_minos: Minos,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct AppSignature<'a> {
    pub info_plist: &'a [u8],
    pub code_resources: Option<&'a [u8]>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Report {
    pub arch: MachoArch,
    pub minos: Minos,
    pub signed_pages: Option<u32>,
}

fn check_header(file: Region<'_>, expected: MachoArch) -> Result<(), MachoError> {
    let magic = file.le32(0)?;
    if matches!(file.be32(0)?, FAT_MAGIC | FAT_MAGIC_64) {
        return Err(MachoError::Fat);
    }
    if magic != MAGIC {
        return Err(MachoError::NotMacho { magic });
    }
    file.slice(0, load::HEADER_SIZE)?;
    let cpu = file.le32(4)?;
    if cpu != expected.cpu_type() {
        let found = match cpu {
            CPU_ARM64 => MachoArch::Arm64.to_string(),
            CPU_X86_64 => MachoArch::X86_64.to_string(),
            other => format!("cputype {other:#x}"),
        };
        return Err(MachoError::Architecture { found, expected });
    }
    match file.le32(12)? {
        MH_EXECUTE => Ok(()),
        file_type => Err(MachoError::NotExecutable { file_type }),
    }
}

pub fn check(bytes: &[u8], expect: &Expectation) -> Result<Report, MachoError> {
    check_with_signature(bytes, *expect, None)
}

pub(crate) fn check_app(
    bytes: &[u8],
    expect: Expectation,
    app: &AppSignature<'_>,
) -> Result<Report, MachoError> {
    check_with_signature(bytes, expect, Some(app))
}

fn check_with_signature(
    bytes: &[u8],
    expect: Expectation,
    app: Option<&AppSignature<'_>>,
) -> Result<Report, MachoError> {
    check_header(
        Region::new(bytes, Fault::Truncated("the Mach header")),
        expect.arch,
    )?;
    let file = Region::new(bytes, Fault::Truncated("the load commands"));
    let commands = load::walk(file)?;
    let minos = commands.minos()?;
    commands.check_entry_point()?;
    if minos > expect.max_minos {
        return Err(MachoError::TooNew {
            found: minos,
            max: expect.max_minos,
        });
    }
    let signed_pages = match (commands.signature, expect.arch) {
        (Some(placement), arch) => Some(signature::verify(
            file,
            placement,
            commands.header_end(),
            arch,
            app,
        )?),
        (None, MachoArch::Arm64) => return Err(MachoError::Unsigned),
        (None, MachoArch::X86_64) => None,
    };
    Ok(Report {
        arch: expect.arch,
        minos,
        signed_pages,
    })
}

fn component(part: &str) -> Option<u32> {
    let digits = !part.is_empty() && part.len() <= 5 && part.bytes().all(|b| b.is_ascii_digit());
    digits.then(|| part.parse().ok()).flatten()
}

pub(crate) fn parse_dot_minos(text: &str) -> Option<Minos> {
    host_version(text)
}

fn host_version(text: &str) -> Option<Minos> {
    let parts = text.split('.').map(component).collect::<Option<Vec<_>>>()?;
    let (major, minor, patch) = match parts.as_slice() {
        [major, minor] => (*major, *minor, 0),
        [major, minor, patch] => (*major, *minor, *patch),
        _ => return None,
    };
    Some(Minos {
        major: u16::try_from(major).ok()?,
        minor: u8::try_from(minor).ok()?,
        patch: u8::try_from(patch).ok()?,
    })
}

#[must_use]
pub fn physical_host_arch<'a>(uname_arch: &'a str, arm64_capable: Option<&str>) -> &'a str {
    if arm64_capable == Some("1") {
        "arm64"
    } else {
        uname_arch
    }
}

pub fn host_runnable(
    arch: MachoArch,
    minos: Minos,
    host_arch: &str,
    host_version_text: &str,
) -> Result<bool, MachoError> {
    let host_arch = MachoArch::parse(host_arch).ok_or(MachoError::HostVersion)?;
    let version = host_version(host_version_text).ok_or(MachoError::HostVersion)?;
    Ok(host_arch == arch && version >= minos)
}
