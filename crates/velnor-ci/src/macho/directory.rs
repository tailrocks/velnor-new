// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use sha2::{Digest, Sha256};

use super::region::Region;
use super::signature::{
    SLOT_DER_ENTITLEMENTS, SLOT_INFO, SLOT_REQUIREMENTS, SLOT_RESOURCES, SLOT_XML_ENTITLEMENTS,
    SuperBlob, malformed, unsupported,
};
use super::{AppSignature, MachoArch, MachoError};

const CS_ADHOC: u32 = 0x2;
const HASH_SHA256: u8 = 2;
const HASH_SIZE: u64 = 32;
const OLDEST_VERSION: u32 = 0x2_0001;
const NEWEST_VERSION: u32 = 0x2_0600;
const SUPPORTS_SCATTER: u32 = 0x2_0100;
const SUPPORTS_TEAM: u32 = 0x2_0200;
const SUPPORTS_CODE_LIMIT_64: u32 = 0x2_0300;
const SUPPORTS_EXEC_SEGMENT: u32 = 0x2_0400;
const SUPPORTS_PRE_ENCRYPT: u32 = 0x2_0500;
const SUPPORTS_LINKAGE: u32 = 0x2_0600;

const VERSION_HEADERS: [(u32, u64); 6] = [
    (SUPPORTS_SCATTER, 48),
    (SUPPORTS_TEAM, 52),
    (SUPPORTS_CODE_LIMIT_64, 64),
    (SUPPORTS_EXEC_SEGMENT, 88),
    (SUPPORTS_PRE_ENCRYPT, 96),
    (SUPPORTS_LINKAGE, 108),
];

struct Directory<'a> {
    region: Region<'a>,
    hash_offset: u64,
    special: u64,
    slots: u64,
    page: u64,
    limit: u64,
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

fn header_len(version: u32) -> u64 {
    VERSION_HEADERS
        .iter()
        .take_while(|(from, _)| version >= *from)
        .last()
        .map_or(44, |(_, len)| *len)
}

fn terminated(region: &Region<'_>, offset: u64, what: &str) -> Result<(), MachoError> {
    let rest = region
        .len()
        .checked_sub(offset)
        .filter(|rest| *rest > 0)
        .ok_or_else(|| malformed(format!("the {what} offset lies outside the code directory")))?;
    if region.slice(offset, rest)?.contains(&0) {
        Ok(())
    } else {
        Err(malformed(format!("the {what} is not NUL-terminated")))
    }
}

fn refuse_extensions(cd: &Region<'_>, version: u32, header: u64) -> Result<(), MachoError> {
    if cd.be32(12)? & CS_ADHOC == 0 {
        return Err(unsupported("the code directory is not ad-hoc signed"));
    }
    if version >= SUPPORTS_PRE_ENCRYPT && cd.be32(92)? != 0 {
        return Err(unsupported("pre-encryption data"));
    }
    if version >= SUPPORTS_LINKAGE && (cd.be32(100)? != 0 || cd.be32(104)? != 0) {
        return Err(unsupported("linkage data"));
    }
    if version >= SUPPORTS_SCATTER && cd.be32(44)? != 0 {
        return Err(unsupported("a scatter vector"));
    }
    let ident = u64::from(cd.be32(20)?);
    if ident < header {
        return Err(malformed(
            "the identifier offset lies inside the fixed header",
        ));
    }
    terminated(cd, ident, "identifier")?;
    let team = if version >= SUPPORTS_TEAM {
        cd.be32(48)?
    } else {
        0
    };
    if team != 0 {
        terminated(cd, u64::from(team), "team identifier")?;
    }
    Ok(())
}

fn page_size(cd: &Region<'_>, arch: MachoArch) -> Result<u64, MachoError> {
    let shift = cd.byte(39)?;
    match (arch, shift) {
        (_, 0) => Err(unsupported("an unpaged code directory")),
        (_, 12) | (MachoArch::Arm64, 14) => Ok(1 << shift),
        _ => Err(unsupported(format!("page size shift {shift} for {arch}"))),
    }
}

fn parse(
    cd: Region<'_>,
    dataoff: u64,
    header_end: u64,
    arch: MachoArch,
) -> Result<Directory<'_>, MachoError> {
    if cd.len() < 44 {
        return Err(malformed(
            "the code directory is shorter than its fixed header",
        ));
    }
    let version = cd.be32(8)?;
    if !(OLDEST_VERSION..=NEWEST_VERSION).contains(&version) {
        return Err(unsupported(format!("code directory version {version:#x}")));
    }
    let header = header_len(version);
    if cd.len() < header {
        return Err(malformed(format!(
            "the code directory is shorter than the {header}-byte header of version {version:#x}"
        )));
    }
    refuse_extensions(&cd, version, header)?;
    let hash_type = cd.byte(37)?;
    if hash_type != HASH_SHA256 {
        return Err(MachoError::HashType { hash_type });
    }
    if u64::from(cd.byte(36)?) != HASH_SIZE {
        return Err(malformed("the hash size is not 32 bytes"));
    }
    let page = page_size(&cd, arch)?;
    let limit = u64::from(cd.be32(32)?);
    if version >= SUPPORTS_CODE_LIMIT_64 && cd.be64(56)? != 0 {
        return Err(unsupported("a 64-bit code limit"));
    }
    if limit != dataoff || limit < header_end {
        return Err(malformed(format!(
            "the code limit {limit} is not the signature offset {dataoff} past the load commands"
        )));
    }
    let directory = Directory {
        hash_offset: u64::from(cd.be32(16)?),
        special: u64::from(cd.be32(24)?),
        slots: u64::from(cd.be32(28)?),
        region: cd,
        page,
        limit,
    };
    directory.check_table(header)?;
    Ok(directory)
}

impl Directory<'_> {
    fn check_table(&self, header: u64) -> Result<(), MachoError> {
        let start = self
            .hash_offset
            .checked_sub(self.special * HASH_SIZE)
            .filter(|start| *start >= header);
        let end = self.hash_offset + self.slots * HASH_SIZE;
        if start.is_none() || end > self.region.len() {
            return Err(malformed("the hash table lies outside the code directory"));
        }
        let expected = self.limit.div_ceil(self.page);
        if self.slots != expected {
            return Err(MachoError::PageCount {
                found: self.slots,
                expected,
                limit: self.limit,
            });
        }
        Ok(())
    }

    fn digest(&self, back: u64, forward: u64) -> Result<[u8; 32], MachoError> {
        (self.hash_offset + forward * HASH_SIZE)
            .checked_sub(back * HASH_SIZE)
            .ok_or_else(|| malformed("a hash slot lies before the code directory"))
            .and_then(|offset| self.region.array(offset))
    }

    fn verify_special(
        &self,
        blob: &SuperBlob<'_>,
        app: Option<&AppSignature<'_>>,
    ) -> Result<(), MachoError> {
        let requirements = blob.bytes(SLOT_REQUIREMENTS)?;
        let xml = if app.is_some() {
            blob.bytes(SLOT_XML_ENTITLEMENTS)?
        } else {
            None
        };
        let der = if app.is_some() {
            blob.bytes(SLOT_DER_ENTITLEMENTS)?
        } else {
            None
        };
        let mut matched = [false; 8];
        for slot in 1..=self.special {
            let digest = self.digest(slot, 0)?;
            if digest == [0; 32] {
                continue;
            }
            let missing_blob = |name: &str| {
                malformed(format!(
                    "the {name} slot names a blob the signature does not hold"
                ))
            };
            let (name, bytes, embedded) = match (u32::try_from(slot), app) {
                (Ok(SLOT_INFO), Some(app)) => ("Info.plist", app.info_plist, false),
                (Ok(SLOT_REQUIREMENTS), _) => (
                    "requirements",
                    requirements.ok_or_else(|| missing_blob("requirements"))?,
                    true,
                ),
                (Ok(SLOT_RESOURCES), Some(app)) => (
                    "CodeResources",
                    app.code_resources.ok_or_else(|| {
                        malformed(
                            "the CodeResources slot names a file the app bundle does not hold",
                        )
                    })?,
                    false,
                ),
                (Ok(SLOT_XML_ENTITLEMENTS), Some(_)) => (
                    "XML entitlements",
                    xml.ok_or_else(|| missing_blob("XML entitlements"))?,
                    true,
                ),
                (Ok(SLOT_DER_ENTITLEMENTS), Some(_)) => (
                    "DER entitlements",
                    der.ok_or_else(|| missing_blob("DER entitlements"))?,
                    true,
                ),
                _ => return Err(unsupported(format!("special slot {slot}"))),
            };
            let source = if embedded {
                "its blob"
            } else {
                "the bundle file"
            };
            if sha256(bytes) != digest {
                return Err(malformed(format!(
                    "the {name} digest does not match {source}"
                )));
            }
            let index = usize::try_from(slot).map_err(|_| malformed("invalid special slot"))?;
            matched[index] = true;
        }
        if app.is_some() {
            for (slot, name) in [(SLOT_INFO, "Info.plist"), (SLOT_RESOURCES, "CodeResources")] {
                if !matched[slot as usize] {
                    return Err(malformed(format!("the {name} has no special-slot digest")));
                }
            }
        }
        for (slot, name, bytes) in [
            (SLOT_REQUIREMENTS, "requirements", requirements),
            (SLOT_XML_ENTITLEMENTS, "XML entitlements", xml),
            (SLOT_DER_ENTITLEMENTS, "DER entitlements", der),
        ] {
            if bytes.is_some() && !matched[slot as usize] {
                return Err(malformed(format!(
                    "the {name} blob has no special-slot digest"
                )));
            }
        }
        Ok(())
    }

    fn verify_pages(&self, file: &Region<'_>) -> Result<(), MachoError> {
        for page in 0..self.slots {
            let start = page * self.page;
            let end = (start + self.page).min(self.limit);
            if sha256(file.slice(start, end - start)?) != self.digest(0, page)? {
                return Err(MachoError::PageHash { page });
            }
        }
        Ok(())
    }
}

pub(super) fn verify(
    file: &Region<'_>,
    blob: &SuperBlob<'_>,
    dataoff: u64,
    header_end: u64,
    arch: MachoArch,
    app: Option<&AppSignature<'_>>,
) -> Result<u32, MachoError> {
    let directory = parse(blob.directory()?, dataoff, header_end, arch)?;
    directory.verify_special(blob, app)?;
    directory.verify_pages(file)?;
    u32::try_from(directory.slots).map_err(|_| malformed("the page count does not fit 32 bits"))
}
