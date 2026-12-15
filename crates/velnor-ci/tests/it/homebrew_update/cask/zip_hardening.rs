// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::io::Write;

use velnor_ci::homebrew::{ArchiveError, Limits, Outcome, UpdateError, UpdateMode};
use velnor_release::ReleaseTarget;
use velnor_release::homebrew::Existing;
use zip::write::SimpleFileOptions;

use super::super::fakes::FakeVerifier;
use super::cask_toml;
use super::world::{CaskWorld, INFO_PLIST, code_resources_entry, macho, zip_bundle, zip_custom};
use crate::macho::bundle;

fn zip_world() -> (CaskWorld, FakeVerifier, Vec<u8>) {
    let base_zip = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.zip\"\n";
    let world = CaskWorld::stable(&cask_toml(base_zip), "v1.0.0", "1.0.0", false);
    let arm_bin = macho(ReleaseTarget::MacosArm64);
    (world, FakeVerifier::default(), arm_bin)
}

fn replace_subslice(haystack: &mut [u8], needle: &[u8], replacement: &[u8]) -> usize {
    assert_eq!(needle.len(), replacement.len());
    let mut hits = 0;
    let mut idx = 0;
    while idx + needle.len() <= haystack.len() {
        if &haystack[idx..idx + needle.len()] == needle {
            haystack[idx..idx + replacement.len()].copy_from_slice(replacement);
            hits += 1;
            idx += needle.len();
        } else {
            idx += 1;
        }
    }
    hits
}

fn replace_first(haystack: &mut [u8], needle: &[u8], replacement: &[u8]) {
    assert_eq!(needle.len(), replacement.len());
    let pos = haystack
        .windows(needle.len())
        .position(|w| w == needle)
        .unwrap_or_else(|| unreachable!("needle missing"));
    haystack[pos..pos + replacement.len()].copy_from_slice(replacement);
}

#[test]
fn zip_rejects_duplicate_cd_polyglot_offset_and_lfh_mismatch() {
    let (mut world, verifier, arm_bin) = zip_world();
    let base = zip_bundle(&[
        ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
        code_resources_entry(),
        ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(0o755)),
        ("a.txt", b"one", Some(0o644)),
        ("b.txt", b"two", Some(0o644)),
    ]);

    let mut dup = base.clone();
    assert_eq!(replace_subslice(&mut dup, b"b.txt", b"a.txt"), 2);
    world.replace_zip(20, dup);
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::Duplicate,
            ..
        })
    ));

    let mut poly = b"#!/bin/sh\necho polyglot\n".to_vec();
    poly.extend_from_slice(&base);
    world.replace_zip(20, poly);
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::Malformed,
            ..
        })
    ));

    let mut lfh_mismatch = base;
    replace_first(&mut lfh_mismatch, b"Widget.app/", b"Xidget.app/");
    world.replace_zip(20, lfh_mismatch);
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::Malformed,
            ..
        })
    ));
}

#[test]
fn zip_enforces_member_cap_and_dir_invariants() {
    let (mut world, verifier, _arm_bin) = zip_world();

    let too_many = zip_custom(|writer| {
        let opts = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for i in 0..10_001 {
            let name = format!("Widget.app/Contents/Resources/f{i:05}");
            writer
                .start_file(&name, opts)
                .unwrap_or_else(|e| unreachable!("{e}"));
        }
    });
    world.replace_zip(20, too_many);
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::Malformed,
            ..
        })
    ));

    let non_empty_dir = zip_custom(|writer| {
        let dir_opts = SimpleFileOptions::default().external_attributes(0o040_755 << 16);
        writer
            .start_file("Widget.app/Contents/", dir_opts)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(b"junk")
            .unwrap_or_else(|e| unreachable!("{e}"));
    });
    world.replace_zip(20, non_empty_dir);
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::Malformed,
            ..
        })
    ));

    let reg_dir = zip_custom(|writer| {
        let reg_opts = SimpleFileOptions::default().external_attributes(0o100_755 << 16);
        writer
            .start_file("Widget.app/extra/", reg_opts)
            .unwrap_or_else(|e| unreachable!("{e}"));
    });
    world.replace_zip(20, reg_dir);
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::UnsupportedMember,
            ..
        })
    ));
}

#[test]
fn zip_enforces_special_file_modes_and_accepts_clean_explicit_dirs() {
    let (mut world, verifier, arm_bin) = zip_world();

    for mode in [0o010_644_u32, 0o020_644_u32] {
        let dev = zip_custom(|writer| {
            let opts = SimpleFileOptions::default().external_attributes(mode << 16);
            writer
                .start_file(
                    "Widget.app/Contents/Info.plist",
                    SimpleFileOptions::default(),
                )
                .unwrap_or_else(|e| unreachable!("{e}"));
            writer
                .write_all(INFO_PLIST)
                .unwrap_or_else(|e| unreachable!("{e}"));
            writer
                .start_file("Widget.app/Contents/MacOS/widget", opts)
                .unwrap_or_else(|e| unreachable!("{e}"));
            writer
                .write_all(&arm_bin)
                .unwrap_or_else(|e| unreachable!("{e}"));
        });
        world.replace_zip(20, dev);
        assert!(matches!(
            world.run(
                UpdateMode::Schedule,
                &Existing::Absent,
                &verifier,
                &Limits::RELEASE
            ),
            Err(UpdateError::Archive {
                failure: ArchiveError::UnsupportedMember,
                ..
            })
        ));
    }

    let ok_with_dirs = zip_custom(|writer| {
        let dir_opts = SimpleFileOptions::default().unix_permissions(0o755);
        for d in [
            "Widget.app/",
            "Widget.app/Contents/",
            "Widget.app/Contents/MacOS/",
        ] {
            writer
                .add_directory(d, dir_opts)
                .unwrap_or_else(|e| unreachable!("{e}"));
        }
        writer
            .start_file(
                "Widget.app/Contents/Info.plist",
                SimpleFileOptions::default().unix_permissions(0o644),
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(INFO_PLIST)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .start_file(
                "Widget.app/Contents/_CodeSignature/CodeResources",
                SimpleFileOptions::default().unix_permissions(0o644),
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(bundle::CODE_RESOURCES)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .start_file(
                "Widget.app/Contents/MacOS/widget",
                SimpleFileOptions::default().unix_permissions(0o755),
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(&arm_bin)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .start_file(
                "Widget.app/Contents/Resources/hello world.txt",
                SimpleFileOptions::default().unix_permissions(0o644),
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(b"hi")
            .unwrap_or_else(|e| unreachable!("{e}"));
    });
    world.replace_zip(20, ok_with_dirs);
    assert!(matches!(
        world.run(UpdateMode::Schedule, &Existing::Absent, &verifier, &Limits::RELEASE),
        Ok(report) if matches!(report.outcome, Outcome::Updated(_))
    ));
}

#[test]
fn zip_rejects_implicit_parent_collisions_and_unsafe_paths() {
    let (mut world, verifier, arm_bin) = zip_world();

    let file_then_child = zip_bundle(&[
        ("Widget.app/Contents", b"file", Some(0o644)),
        ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
        code_resources_entry(),
        ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(0o755)),
    ]);
    world.replace_zip(20, file_then_child);
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::Collision,
            ..
        })
    ));

    let child_then_file = zip_bundle(&[
        ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
        code_resources_entry(),
        ("Widget.app/contents", b"file", Some(0o644)),
        ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(0o755)),
    ]);
    world.replace_zip(20, child_then_file);
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::Collision,
            ..
        })
    ));

    let case_dir = zip_custom(|writer| {
        writer
            .start_file(
                "Widget.app/Contents/Info.plist",
                SimpleFileOptions::default(),
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(INFO_PLIST)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .add_directory("widget.app/", SimpleFileOptions::default())
            .unwrap_or_else(|e| unreachable!("{e}"));
    });
    world.replace_zip(20, case_dir);
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::Collision,
            ..
        })
    ));

    for bad in [
        "Widget.app/bad\x07file",
        "Widget.app/a\\b",
        "Widget.app/caf\u{e9}",
        "Widget.app/../evil",
    ] {
        let z = zip_bundle(&[(bad, b"x", Some(0o644))]);
        world.replace_zip(20, z);
        assert!(
            matches!(
                world.run(
                    UpdateMode::Schedule,
                    &Existing::Absent,
                    &verifier,
                    &Limits::RELEASE
                ),
                Err(UpdateError::Archive {
                    failure: ArchiveError::UnsafePath,
                    ..
                })
            ),
            "{bad}"
        );
    }
}
