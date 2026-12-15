// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::directory;
use super::region::{Fault, Region};
use super::{AppSignature, MachoArch, MachoError};

pub(super) const SIGNATURE: Fault = Fault::Signature("a field lies outside its blob");
const SUPER_BLOB: u32 = 0xfade_0cc0;
const CODE_DIRECTORY: u32 = 0xfade_0c02;
const REQUIREMENTS: u32 = 0xfade_0c01;
const CMS_WRAPPER: u32 = 0xfade_0b01;
const XML_ENTITLEMENTS: u32 = 0xfade_7171;
const DER_ENTITLEMENTS: u32 = 0xfade_7172;
pub(super) const SLOT_DIRECTORY: u32 = 0;
pub(super) const SLOT_INFO: u32 = 1;
pub(super) const SLOT_REQUIREMENTS: u32 = 2;
pub(super) const SLOT_RESOURCES: u32 = 3;
pub(super) const SLOT_XML_ENTITLEMENTS: u32 = 5;
pub(super) const SLOT_DER_ENTITLEMENTS: u32 = 7;
const SLOT_CMS: u32 = 0x1_0000;
const SLOT_ALTERNATES: std::ops::Range<u32> = 0x1000..0x1005;
const MAX_CHILDREN: u64 = 16;
const INDEX_ENTRY: u64 = 8;
const SUPER_BLOB_HEADER: u64 = 12;

pub(super) fn malformed(reason: impl Into<String>) -> MachoError {
    MachoError::SignatureMalformed {
        reason: reason.into(),
    }
}

pub(super) fn unsupported(reason: impl Into<String>) -> MachoError {
    MachoError::SignatureUnsupported {
        reason: reason.into(),
    }
}

#[derive(Debug, Clone, Copy)]
struct Child {
    slot: u32,
    offset: u64,
    length: u64,
    magic: u32,
}

#[derive(Debug)]
pub(super) struct SuperBlob<'a> {
    region: Region<'a>,
    children: Vec<Child>,
}

impl<'a> SuperBlob<'a> {
    fn parse(blob: Region<'a>, app: bool) -> Result<Self, MachoError> {
        if blob.be32(0)? != SUPER_BLOB {
            return Err(malformed("the signature is not a SuperBlob"));
        }
        let length = u64::from(blob.be32(4)?);
        let count = u64::from(blob.be32(8)?);
        let index_end = SUPER_BLOB_HEADER + INDEX_ENTRY * count;
        if length > blob.len() || index_end > length {
            return Err(malformed("the SuperBlob length does not fit its index"));
        }
        if count > MAX_CHILDREN {
            return Err(unsupported(format!(
                "the SuperBlob holds {count} blobs, more than {MAX_CHILDREN}"
            )));
        }
        let region = blob.sub(0, length, SIGNATURE)?;
        let children = (0..count)
            .map(|index| Child::read(&region, index, index_end))
            .collect::<Result<Vec<_>, _>>()?;
        let blob = Self { region, children };
        blob.check_layout(app)?;
        Ok(blob)
    }

    fn check_layout(&self, app: bool) -> Result<(), MachoError> {
        let mut by_offset = self.children.clone();
        by_offset.sort_by_key(|child| child.offset);
        for pair in by_offset.windows(2) {
            if let [first, second] = pair
                && first.offset + first.length > second.offset
            {
                return Err(malformed("two blobs overlap"));
            }
        }
        let mut slots = self
            .children
            .iter()
            .map(|child| child.slot)
            .collect::<Vec<_>>();
        slots.sort_unstable();
        if slots.windows(2).any(|pair| pair.first() == pair.get(1)) {
            return Err(malformed("two blobs share one slot"));
        }
        self.children
            .iter()
            .try_for_each(|child| child.classify(app))
    }

    fn child(&self, slot: u32) -> Option<&Child> {
        self.children.iter().find(|child| child.slot == slot)
    }

    pub(super) fn bytes(&self, slot: u32) -> Result<Option<&'a [u8]>, MachoError> {
        self.child(slot)
            .map(|child| self.region.slice(child.offset, child.length))
            .transpose()
    }

    pub(super) fn directory(&self) -> Result<Region<'a>, MachoError> {
        let child = self
            .child(SLOT_DIRECTORY)
            .ok_or_else(|| malformed("the SuperBlob holds no CodeDirectory"))?;
        self.region.sub(child.offset, child.length, SIGNATURE)
    }
}

impl Child {
    fn read(region: &Region<'_>, index: u64, index_end: u64) -> Result<Self, MachoError> {
        let entry = SUPER_BLOB_HEADER + INDEX_ENTRY * index;
        let slot = region.be32(entry)?;
        let offset = u64::from(region.be32(entry + 4)?);
        if offset < index_end {
            return Err(malformed(format!("blob {slot:#x} starts inside the index")));
        }
        let magic = region.be32(offset)?;
        let length = u64::from(region.be32(offset + 4)?);
        let end = offset
            .checked_add(length)
            .filter(|end| *end <= region.len());
        if length < INDEX_ENTRY || end.is_none() {
            return Err(malformed(format!(
                "blob {slot:#x} lies outside the SuperBlob"
            )));
        }
        Ok(Self {
            slot,
            offset,
            length,
            magic,
        })
    }

    fn classify(&self, app: bool) -> Result<(), MachoError> {
        let (expected, name) = match self.slot {
            SLOT_DIRECTORY => (CODE_DIRECTORY, "the CodeDirectory"),
            SLOT_REQUIREMENTS => (REQUIREMENTS, "the requirements blob"),
            SLOT_XML_ENTITLEMENTS if app => (XML_ENTITLEMENTS, "the XML entitlements blob"),
            SLOT_DER_ENTITLEMENTS if app => (DER_ENTITLEMENTS, "the DER entitlements blob"),
            SLOT_CMS => (CMS_WRAPPER, "the CMS wrapper"),
            slot if SLOT_ALTERNATES.contains(&slot) => {
                return Err(unsupported("alternate CodeDirectories are not supported"));
            }
            slot => return Err(unsupported(format!("blob slot {slot:#x}"))),
        };
        if self.magic != expected {
            return Err(malformed(format!("{name} has magic {:#010x}", self.magic)));
        }
        if self.slot == SLOT_CMS && self.length != INDEX_ENTRY {
            return Err(malformed("the CMS wrapper is not empty"));
        }
        Ok(())
    }
}

pub(super) fn verify(
    file: Region<'_>,
    (dataoff, datasize): (u32, u32),
    header_end: u64,
    arch: MachoArch,
    app: Option<&AppSignature<'_>>,
) -> Result<u32, MachoError> {
    let (dataoff, datasize) = (u64::from(dataoff), u64::from(datasize));
    let end = dataoff + datasize;
    if end > file.len() {
        return Err(MachoError::Truncated {
            what: "the code signature",
        });
    }
    if end < file.len() {
        return Err(malformed("bytes follow the code signature"));
    }
    let blob = SuperBlob::parse(file.sub(dataoff, datasize, SIGNATURE)?, app.is_some())?;
    directory::verify(&file, &blob, dataoff, header_end, arch, app)
}
