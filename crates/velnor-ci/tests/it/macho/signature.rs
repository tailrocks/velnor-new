// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use sha2::{Digest, Sha256};
use velnor_ci::macho::{MachoArch, MachoError};

use super::image::{
    Image, LC_CODE_SIGNATURE, LC_MAIN, LC_SOURCE_VERSION, Parts, blob, long, narrow, wide, wide64,
};
use super::{ARM64_LD64, X86_64_LD64, check_at_11};

pub(super) const REQUIREMENTS: u32 = 0xfade_0c01;
pub(super) const CMS_WRAPPER: u32 = 0xfade_0b01;
const FLAGS: usize = 12;
const HASH_OFFSET: usize = 16;
const IDENT_OFFSET: usize = 20;
const SPECIAL_SLOTS: usize = 24;
const CODE_SLOTS: usize = 28;
const CODE_LIMIT: usize = 32;
const HASH_SIZE: usize = 36;
const HASH_TYPE: usize = 37;
const PAGE_SHIFT: usize = 39;
const SCATTER: usize = 44;
const TEAM: usize = 48;
const CODE_LIMIT_64: usize = 56;

pub(super) fn arm64() -> Image {
    Image::fixture(ARM64_LD64)
}

fn intel() -> Image {
    Image::fixture(X86_64_LD64)
}

pub(super) fn edited(image: &Image, edit: impl FnOnce(&mut Parts)) -> Image {
    let mut parts = image.parts();
    edit(&mut parts);
    parts.assemble()
}

pub(super) fn refusal(image: &Image, arch: MachoArch) -> MachoError {
    check_at_11(image, arch)
        .err()
        .unwrap_or_else(|| unreachable!("the mutated signature was accepted"))
}

pub(super) fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

pub(super) fn malformed(error: MachoError, needle: &str) {
    match error {
        MachoError::SignatureMalformed { reason } => {
            assert!(reason.contains(needle), "{reason} should mention {needle}");
        }
        other => unreachable!("{other:?}"),
    }
}

pub(super) fn unsupported(error: MachoError, needle: &str) {
    match error {
        MachoError::SignatureUnsupported { reason } => {
            assert!(reason.contains(needle), "{reason} should mention {needle}");
        }
        other => unreachable!("{other:?}"),
    }
}

pub(super) fn requirements() -> Vec<u8> {
    blob(REQUIREMENTS, 12, &[0; 4])
}

pub(super) fn signer_layout(image: &Image) -> Image {
    edited(image, |parts| {
        parts.with_special_slots(2);
        parts.set_special(2, digest(&requirements()));
        parts.children.push((2, requirements()));
        parts.children.push((0x1_0000, blob(CMS_WRAPPER, 8, &[])));
        parts.rehash_on_assemble = true;
    })
}

#[test]
fn a_changed_byte_in_any_signed_page_is_refused_naming_the_page() {
    for (image, arch) in [(arm64(), MachoArch::Arm64), (intel(), MachoArch::X86_64)] {
        let page = 1usize << image.bytes[image.directory() + PAGE_SHIFT];
        let entry = wide64(image.le64(image.command(LC_MAIN) + 8));
        let padding = image.header_end();
        for at in [entry, padding, image.signature().0 - 1] {
            let mut changed = image.clone();
            changed.bytes[at] ^= 1;
            assert_eq!(
                refusal(&changed, arch),
                MachoError::PageHash {
                    page: long(at / page)
                },
                "{at}"
            );
        }
    }
}

#[test]
fn the_signature_must_be_the_last_part_of_the_file() {
    let mut trailing = arm64();
    trailing.bytes.push(0);
    malformed(refusal(&trailing, MachoArch::Arm64), "bytes follow");
    let mut short = arm64();
    let command = short.command(LC_CODE_SIGNATURE) + 12;
    short.set_le32(command, short.le32(command) + 1);
    assert_eq!(
        refusal(&short, MachoArch::Arm64),
        MachoError::Truncated {
            what: "the code signature"
        }
    );
}

#[test]
fn a_present_x86_64_signature_is_verified_like_an_arm64_one_including_the_adhoc_flag() {
    let image = intel();
    assert!(check_at_11(&image, MachoArch::X86_64).is_ok());
    let not_adhoc = edited(&image, |parts| parts.set_cd32(FLAGS, 0x2_0000));
    unsupported(refusal(&not_adhoc, MachoArch::X86_64), "not ad-hoc signed");
    let mut changed = image.clone();
    changed.bytes[image.signature().0 - 1] ^= 1;
    assert!(matches!(
        refusal(&changed, MachoArch::X86_64),
        MachoError::PageHash { .. }
    ));
    let wrong_hash = edited(&image, |parts| parts.directory[HASH_TYPE] = 1);
    assert_eq!(
        refusal(&wrong_hash, MachoArch::X86_64),
        MachoError::HashType { hash_type: 1 }
    );
}

#[test]
fn an_unsigned_file_is_refused_for_arm64_and_accepted_for_x86_64() {
    let mut unsigned = arm64();
    unsigned.retag(LC_CODE_SIGNATURE, LC_SOURCE_VERSION);
    assert_eq!(refusal(&unsigned, MachoArch::Arm64), MachoError::Unsigned);
    let mut unsigned_intel = intel();
    unsigned_intel.retag(LC_CODE_SIGNATURE, LC_SOURCE_VERSION);
    let report =
        check_at_11(&unsigned_intel, MachoArch::X86_64).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(report.signed_pages, None);
}

#[test]
fn the_signer_layout_with_requirements_and_an_empty_wrapper_is_accepted() {
    for (image, arch) in [(arm64(), MachoArch::Arm64), (intel(), MachoArch::X86_64)] {
        let report =
            check_at_11(&signer_layout(&image), arch).unwrap_or_else(|e| unreachable!("{e}"));
        assert!(report.signed_pages.is_some());
    }
}

#[test]
fn sixteen_kilobyte_pages_are_accepted_for_arm64_only() {
    let resized = |image: &Image| {
        edited(image, |parts| {
            let limit = wide(parts.cd32(CODE_LIMIT));
            parts.directory[PAGE_SHIFT] = 14;
            parts.set_cd32(CODE_SLOTS, narrow(limit.div_ceil(1 << 14)));
            parts.rehash_on_assemble = true;
        })
    };
    let report =
        check_at_11(&resized(&arm64()), MachoArch::Arm64).unwrap_or_else(|e| unreachable!("{e}"));
    assert!(report.signed_pages.is_some());
    unsupported(
        refusal(&resized(&intel()), MachoArch::X86_64),
        "page size shift 14",
    );
}

#[test]
fn the_page_table_must_cover_exactly_the_signed_length() {
    let image = arm64();
    let (dataoff, _) = image.signature();
    let slots = image.be32(image.directory() + CODE_SLOTS);
    for found in [0, slots - 1] {
        let mutated = edited(&image, |parts| parts.set_cd32(CODE_SLOTS, found));
        match refusal(&mutated, MachoArch::Arm64) {
            MachoError::PageCount {
                found: reported,
                expected,
                limit,
            } => {
                assert_eq!(reported, u64::from(found));
                assert_eq!((expected, limit), (u64::from(slots), long(dataoff)));
            }
            other => unreachable!("{other:?}"),
        }
    }
    let one_too_many = edited(&image, |parts| parts.set_cd32(CODE_SLOTS, slots + 1));
    malformed(refusal(&one_too_many, MachoArch::Arm64), "hash table");
    let shortened = edited(&image, |parts| {
        parts.set_cd32(CODE_LIMIT, narrow(dataoff) - 1);
    });
    malformed(refusal(&shortened, MachoArch::Arm64), "code limit");
    let too_short = edited(&image, |parts| parts.set_cd32(CODE_LIMIT, 8));
    malformed(refusal(&too_short, MachoArch::Arm64), "code limit");
}

#[test]
fn the_code_directory_header_is_validated_for_its_declared_version() {
    let header_cases: [(&str, usize, u32, Option<&str>); 9] = [
        (
            "hash table outside",
            HASH_OFFSET,
            0x00ff_ffff,
            Some("hash table"),
        ),
        (
            "special slots outside",
            SPECIAL_SLOTS,
            0x1000_0000,
            Some("hash table"),
        ),
        (
            "identifier outside",
            IDENT_OFFSET,
            0x00ff_ffff,
            Some("identifier"),
        ),
        (
            "identifier in the header",
            IDENT_OFFSET,
            0,
            Some("identifier"),
        ),
        ("team outside", TEAM, 0x00ff_ffff, Some("team identifier")),
        ("not ad-hoc", FLAGS, 0x2_0000, None),
        ("scatter", SCATTER, 1, None),
        ("version above", 8, 0x2_0700, None),
        ("version below", 8, 0x2_0000, None),
    ];
    for (name, at, value, needle) in header_cases {
        let mutated = edited(&arm64(), |parts| parts.set_cd32(at, value));
        match (refusal(&mutated, MachoArch::Arm64), needle) {
            (error @ MachoError::SignatureMalformed { .. }, Some(needle)) => {
                malformed(error, needle);
            }
            (error @ MachoError::SignatureUnsupported { .. }, None) => {
                unsupported(error, "");
            }
            (other, _) => unreachable!("{name}: {other:?}"),
        }
    }
}

#[test]
fn hash_algorithm_pre_encryption_and_wide_limits_are_refused_explicitly() {
    let image = arm64();
    let with = |edit: fn(&mut Parts)| refusal(&edited(&image, edit), MachoArch::Arm64);
    assert_eq!(
        with(|parts| parts.directory[HASH_TYPE] = 1),
        MachoError::HashType { hash_type: 1 }
    );
    malformed(with(|parts| parts.directory[HASH_SIZE] = 20), "hash size");
    unsupported(with(|parts| parts.directory[PAGE_SHIFT] = 0), "unpaged");
    unsupported(
        with(|parts| parts.directory[PAGE_SHIFT] = 13),
        "page size shift 13",
    );
    unsupported(with(|parts| parts.set_cd32(8, 0x2_0500)), "pre-encryption");
    unsupported(
        with(|parts| {
            parts.set_cd32(CODE_LIMIT_64, 1);
            parts.set_cd32(CODE_LIMIT_64 + 4, 1);
        }),
        "64-bit code limit",
    );
    unsupported(
        with(|parts| {
            let limit = parts.cd32(CODE_LIMIT);
            parts.set_cd32(CODE_LIMIT, limit - 1);
            parts.set_cd32(CODE_LIMIT_64 + 4, 1);
        }),
        "64-bit code limit",
    );
    malformed(
        with(|parts| {
            parts.directory.truncate(40);
            parts.set_cd32(4, 40);
        }),
        "shorter than its fixed header",
    );
}
