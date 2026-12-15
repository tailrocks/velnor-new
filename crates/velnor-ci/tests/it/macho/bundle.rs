// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::image::{Image, blob};
use super::signature::{CMS_WRAPPER, arm64, digest, edited, requirements};

pub(crate) const XML_ENTITLEMENTS: u32 = 0xfade_7171;
pub(crate) const DER_ENTITLEMENTS: u32 = 0xfade_7172;
pub(crate) const CODE_RESOURCES: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>files</key><dict/></dict></plist>\n";
const XML_BODY: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?><plist version=\"1.0\"><dict><key>com.apple.security.app-sandbox</key><true/></dict></plist>\n";
const DER_BODY: &[u8] = &[0x30, 0x03, 0x02, 0x01, 0x01];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Entitlements {
    None,
    XmlAndDer,
}

pub(crate) struct BundleImage(Image);

fn entitlement(magic: u32, body: &[u8]) -> Vec<u8> {
    let length = u32::try_from(8 + body.len()).unwrap_or_else(|e| unreachable!("{e}"));
    blob(magic, length, body)
}

pub(crate) fn image(info: &[u8], resources: &[u8], entitlements: Entitlements) -> BundleImage {
    BundleImage(edited(&arm64(), |parts| {
        let requirements = requirements();
        let extended = entitlements == Entitlements::XmlAndDer;
        parts.with_special_slots(if extended { 7 } else { 3 });
        parts.set_special(1, digest(info));
        parts.set_special(2, digest(&requirements));
        parts.set_special(3, digest(resources));
        parts.children.push((2, requirements));
        parts.children.push((0x1_0000, blob(CMS_WRAPPER, 8, &[])));
        if extended {
            let xml = entitlement(XML_ENTITLEMENTS, XML_BODY);
            let der = entitlement(DER_ENTITLEMENTS, DER_BODY);
            parts.set_special(5, digest(&xml));
            parts.set_special(7, digest(&der));
            parts.children.push((5, xml));
            parts.children.push((7, der));
        }
        parts.rehash_on_assemble = true;
    }))
}

pub(crate) fn bytes(info: &[u8], resources: &[u8], entitlements: Entitlements) -> Vec<u8> {
    image(info, resources, entitlements).0.bytes
}

impl BundleImage {
    pub(crate) fn into_bytes(self) -> Vec<u8> {
        self.0.bytes
    }

    pub(crate) fn without_slot(&self, slot: usize) -> Self {
        Self(edited(&self.0, |parts| {
            parts.set_special(slot, [0; 32]);
        }))
    }

    pub(crate) fn without_blob(&self, slot: u32) -> Self {
        Self(edited(&self.0, |parts| {
            parts.children.retain(|(child, _)| *child != slot);
        }))
    }

    pub(crate) fn with_stale_blob_digest(&self, slot: u32) -> Self {
        Self(edited(&self.0, |parts| {
            let (_, bytes) = parts
                .children
                .iter_mut()
                .find(|(child, _)| *child == slot)
                .unwrap_or_else(|| unreachable!("missing blob slot {slot}"));
            let last = bytes
                .last_mut()
                .unwrap_or_else(|| unreachable!("empty blob"));
            *last ^= 1;
        }))
    }

    pub(crate) fn with_wrong_blob_magic(&self, slot: u32) -> Self {
        Self(edited(&self.0, |parts| {
            let changed = {
                let (_, bytes) = parts
                    .children
                    .iter_mut()
                    .find(|(child, _)| *child == slot)
                    .unwrap_or_else(|| unreachable!("missing blob slot {slot}"));
                bytes[..4].copy_from_slice(&0xfade_0c99_u32.to_be_bytes());
                digest(bytes)
            };
            parts.set_special(slot as usize, changed);
        }))
    }
}
