// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::macho::{MachoArch, MachoError};

use super::image::{Image, blob, wide};
use super::signature::{
    CMS_WRAPPER, REQUIREMENTS, arm64, digest, edited, malformed, refusal, requirements,
    signer_layout, unsupported,
};
use super::{X86_64_CODESIGN, check_at_11};

#[test]
fn only_the_single_directory_layout_of_a_linker_or_signer_is_supported() {
    let image = arm64();
    let with_child = |slot: u32, child: Vec<u8>| {
        edited(&image, |parts| {
            parts.children.push((slot, child));
            parts.rehash_on_assemble = true;
        })
    };
    let directory = image.parts().directory;
    for slot in [0x1000, 0x1004, 5, 0x20000] {
        let mutated = with_child(slot, directory.clone());
        unsupported(
            refusal(&mutated, MachoArch::Arm64),
            if (0x1000..0x1005).contains(&slot) {
                "alternate"
            } else {
                "blob slot"
            },
        );
    }
    malformed(
        refusal(&with_child(2, requirements()), MachoArch::Arm64),
        "no special-slot digest",
    );
    let twice = edited(&image, |parts| {
        parts.children.push((2, requirements()));
        parts.children.push((2, requirements()));
        parts.rehash_on_assemble = true;
    });
    malformed(refusal(&twice, MachoArch::Arm64), "share one slot");
    for (slot, child, needle) in [
        (
            2,
            blob(0xfade_0c99, 12, &[0; 4]),
            "requirements blob has magic",
        ),
        (0x1_0000, blob(CMS_WRAPPER, 12, &[0; 4]), "not empty"),
        (0x1_0000, blob(0xfade_0b02, 8, &[]), "CMS wrapper has magic"),
    ] {
        malformed(refusal(&with_child(slot, child), MachoArch::Arm64), needle);
    }
    let many = edited(&image, |parts| {
        for slot in 0x30..0x40 {
            parts.children.push((slot, blob(REQUIREMENTS, 8, &[])));
        }
        parts.rehash_on_assemble = true;
    });
    unsupported(refusal(&many, MachoArch::Arm64), "more than 16");
    let wrong_directory = edited(&image, |parts| {
        parts.directory[..4].copy_from_slice(&REQUIREMENTS.to_be_bytes());
    });
    malformed(
        refusal(&wrong_directory, MachoArch::Arm64),
        "CodeDirectory has magic",
    );
}

#[test]
fn special_slots_must_match_the_blobs_the_signature_holds() {
    let image = arm64();
    let flipped = edited(&image, |parts| {
        parts.with_special_slots(2);
        parts.set_special(2, digest(b"another blob"));
        parts.children.push((2, requirements()));
        parts.rehash_on_assemble = true;
    });
    malformed(refusal(&flipped, MachoArch::Arm64), "does not match");
    let no_blob = edited(&image, |parts| {
        parts.with_special_slots(2);
        parts.set_special(2, digest(&requirements()));
        parts.rehash_on_assemble = true;
    });
    malformed(refusal(&no_blob, MachoArch::Arm64), "does not hold");
    let info_plist = edited(&image, |parts| {
        parts.with_special_slots(2);
        parts.set_special(1, digest(b"Info.plist"));
        parts.rehash_on_assemble = true;
    });
    unsupported(refusal(&info_plist, MachoArch::Arm64), "special slot 1");
}

type IndexMutation = fn(&mut Image, usize);

#[test]
fn the_superblob_index_must_describe_non_overlapping_blobs_inside_the_signature() {
    let signed = signer_layout(&arm64());
    let (start, _) = signed.signature();
    let cases: [(&str, IndexMutation, &str); 5] = [
        (
            "magic",
            |image, start| image.set_be32(start, 0xfade_0c01),
            "not a SuperBlob",
        ),
        (
            "length",
            |image, start| image.set_be32(start + 4, 0x00ff_ffff),
            "does not fit",
        ),
        (
            "count",
            |image, start| image.set_be32(start + 8, 0x00ff_ffff),
            "does not fit",
        ),
        (
            "overlap",
            |image, start| {
                let first = image.be32(start + 12 + 4);
                image.set_be32(start + 12 + 8 + 4, first);
            },
            "overlap",
        ),
        (
            "inside the index",
            |image, start| image.set_be32(start + 12 + 4, 8),
            "inside the index",
        ),
    ];
    for (name, mutate, needle) in cases {
        let mut mutated = signed.clone();
        mutate(&mut mutated, start);
        let error = refusal(&mutated, MachoArch::Arm64);
        match error {
            MachoError::SignatureMalformed { ref reason } => {
                assert!(reason.contains(needle), "{name}: {reason}");
            }
            ref other => unreachable!("{name}: {other:?}"),
        }
    }
    let mut outside = signed.clone();
    let child = start + 12 + 8 + 4;
    let offset = wide(outside.be32(child));
    outside.set_be32(start + offset + 4, 0x00ff_ffff);
    malformed(
        refusal(&outside, MachoArch::Arm64),
        "lies outside the SuperBlob",
    );
}

#[test]
fn the_signature_of_apples_codesign_is_accepted_and_its_blobs_are_authenticated() {
    let image = Image::fixture(X86_64_CODESIGN);
    let requirements = image
        .child(2)
        .unwrap_or_else(|| unreachable!("codesign writes a requirements blob"));
    let wrapper = image
        .child(0x1_0000)
        .unwrap_or_else(|| unreachable!("codesign writes a CMS wrapper"));
    assert_eq!(image.be32(wrapper), CMS_WRAPPER);
    assert_eq!(image.be32(wrapper + 4), 8);
    assert!(check_at_11(&image, MachoArch::X86_64).is_ok());

    let mut changed_requirements = image.clone();
    changed_requirements.bytes[requirements + 8] ^= 1;
    malformed(
        refusal(&changed_requirements, MachoArch::X86_64),
        "requirements digest does not match",
    );
    let mut changed_wrapper = image.clone();
    changed_wrapper.set_be32(wrapper, 0xfade_0b02);
    malformed(
        refusal(&changed_wrapper, MachoArch::X86_64),
        "CMS wrapper has magic",
    );
}
