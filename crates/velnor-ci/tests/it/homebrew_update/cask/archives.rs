// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::{ArchiveError, Limits, Outcome, UpdateError, UpdateMode};
use velnor_release::ReleaseTarget;
use velnor_release::homebrew::Existing;

use super::super::fakes::FakeVerifier;
use super::cask_toml;
use super::world::{
    CaskWorld, INFO_PLIST, code_resources_entry, dmg_bytes, macho, valid_zip_for, zip_bundle,
    zip_with_symlink,
};

#[test]
fn zip_verification_enforces_arch_collision_plist_and_symlink() {
    let base_zip = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.zip\"\n";
    let mut world = CaskWorld::stable(&cask_toml(base_zip), "v1.0.0", "1.0.0", false);
    let verifier = FakeVerifier::default();
    let arm_bin = macho(ReleaseTarget::MacosArm64);
    let x64_bin = macho(ReleaseTarget::MacosX64);
    world.replace_zip(
        20,
        zip_bundle(&[
            ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
            code_resources_entry(),
            ("Widget.app/Contents/MacOS/widget", &x64_bin, Some(0o755)),
        ]),
    );
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Macho { .. })
    ));

    world.replace_zip(
        20,
        zip_bundle(&[
            ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
            ("widget.app/contents/info.plist", INFO_PLIST, Some(0o644)),
            ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(0o755)),
        ]),
    );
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

    world.replace_zip(
        20,
        zip_bundle(&[
            ("Info.plist", INFO_PLIST, Some(0o644)),
            ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(0o755)),
        ]),
    );
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::MissingInfoPlist,
            ..
        })
    ));

    world.replace_zip(
        20,
        zip_bundle(&[
            ("Other.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
            ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(0o755)),
        ]),
    );
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::MissingInfoPlist,
            ..
        })
    ));

    world.replace_zip(
        20,
        zip_with_symlink(
            &[("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644))],
            "Widget.app/Contents/MacOS/widget",
            "/usr/bin/true",
        ),
    );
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
fn zip_verification_enforces_limits_and_minos() {
    let base_zip = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.zip\"\n";
    let mut world = CaskWorld::stable(&cask_toml(base_zip), "v1.0.0", "1.0.0", false);
    let verifier = FakeVerifier::default();
    let x64_bin = macho(ReleaseTarget::MacosX64);

    world.replace_zip(20, valid_zip_for("Widget.app", ReleaseTarget::MacosArm64));
    let tiny_expanded = Limits {
        expanded: 64,
        ..Limits::RELEASE
    };
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &tiny_expanded
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::ExpandedTooLarge,
            ..
        })
    ));

    let tiny_download = Limits {
        download: 32,
        ..Limits::RELEASE
    };
    assert!(
        world
            .run(
                UpdateMode::Schedule,
                &Existing::Absent,
                &verifier,
                &tiny_download
            )
            .is_err()
    );

    let x64_old = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\nmacos_deployment_target = \"10.15\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-x64 = \"widget-x64.zip\"\n";
    let mut x64_world = CaskWorld::stable(&cask_toml(x64_old), "v1.0.0", "1.0.0", false);
    x64_world.bodies.insert(
        20,
        zip_bundle(&[
            ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
            code_resources_entry(),
            ("Widget.app/Contents/MacOS/widget", &x64_bin, Some(0o755)),
        ]),
    );
    x64_world.rebuild_sums();
    assert!(matches!(
        x64_world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Macho { .. })
    ));
}

#[test]
fn unsigned_x86_64_app_bundles_do_not_require_code_resources() {
    let base_zip = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-x64 = \"widget-x64.zip\"\n";
    let mut world = CaskWorld::stable(&cask_toml(base_zip), "v1.0.0", "1.0.0", false);
    let x64_bin = macho(ReleaseTarget::MacosX64);
    world.replace_zip(
        20,
        zip_bundle(&[
            ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
            ("Widget.app/Contents/MacOS/widget", &x64_bin, Some(0o755)),
        ]),
    );
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &FakeVerifier::default(),
            &Limits::RELEASE
        ),
        Ok(report) if matches!(report.outcome, Outcome::Updated(_))
    ));
}

#[test]
fn dmg_verification_enforces_trailer_size_and_download_limit() {
    let base_dmg = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.dmg\"\n";
    let mut world = CaskWorld::stable(&cask_toml(base_dmg), "v1.0.0", "1.0.0", false);
    let verifier = FakeVerifier::default();

    world.bodies.insert(20, vec![0_u8; 511]);
    world.rebuild_sums();
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::InvalidDmg,
            ..
        })
    ));

    let mut bad_magic = dmg_bytes(1024);
    let trailer = bad_magic.len() - 512;
    bad_magic[trailer..trailer + 4].copy_from_slice(b"evil");
    world.bodies.insert(20, bad_magic);
    world.rebuild_sums();
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::InvalidDmg,
            ..
        })
    ));

    world.bodies.insert(20, dmg_bytes(1024));
    world.rebuild_sums();
    let tiny = Limits {
        download: 512,
        ..Limits::RELEASE
    };
    assert!(
        world
            .run(UpdateMode::Schedule, &Existing::Absent, &verifier, &tiny)
            .is_err()
    );
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Ok(report) if matches!(report.outcome, Outcome::Updated(_))
    ));
}
