// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::macho::MachoArch;

use super::image::Image;
use super::signature::{CMS_WRAPPER, REQUIREMENTS, malformed, refusal};
use super::{ARM64_CODESIGN, check_at_11};

const SLOT_REQUIREMENTS: u32 = 2;
const SLOT_CMS: u32 = 0x1_0000;
const BLOB_HEADER: usize = 8;

fn codesigned() -> Image {
    Image::fixture(ARM64_CODESIGN)
}

fn blob_at(image: &Image, slot: u32) -> usize {
    image
        .child(slot)
        .unwrap_or_else(|| unreachable!("codesign wrote no blob in slot {slot:#x}"))
}

#[test]
fn a_binary_signed_by_codesign_is_accepted_with_its_requirements_and_empty_cms_wrapper() {
    let image = codesigned();
    assert_eq!(image.be32(blob_at(&image, SLOT_REQUIREMENTS)), REQUIREMENTS);
    let wrapper = blob_at(&image, SLOT_CMS);
    assert_eq!(image.be32(wrapper), CMS_WRAPPER);
    assert_eq!(image.be32(wrapper + 4), 8);
    let report = check_at_11(&image, MachoArch::Arm64).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(report.signed_pages.is_some());
}

#[test]
fn one_changed_byte_of_the_requirements_blob_of_a_codesigned_binary_is_refused() {
    let mut image = codesigned();
    let body = blob_at(&image, SLOT_REQUIREMENTS) + BLOB_HEADER;
    image.bytes[body] ^= 1;
    malformed(
        refusal(&image, MachoArch::Arm64),
        "requirements digest does not match",
    );
}

#[test]
fn one_changed_byte_of_the_cms_wrapper_magic_of_a_codesigned_binary_is_refused() {
    let mut image = codesigned();
    let magic = blob_at(&image, SLOT_CMS);
    image.bytes[magic + 3] ^= 1;
    malformed(refusal(&image, MachoArch::Arm64), "CMS wrapper has magic");
}
