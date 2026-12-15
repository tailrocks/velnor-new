// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::error::Error;
use std::io::{Cursor, Write};

use velnor_ci::homebrew::{ArchiveError, Limits, Outcome, UpdateError, UpdateMode};
use velnor_release::ReleaseTarget;
use velnor_release::homebrew::Existing;
use zip::ZipArchive;
use zip::write::SimpleFileOptions;

use super::super::fakes::FakeVerifier;
use super::super::world::data;
use super::cask_toml;
use super::world::{CaskWorld, INFO_PLIST, code_resources_entry, macho, zip_bundle, zip_custom};
use crate::macho::bundle;

fn zip_world() -> (CaskWorld, FakeVerifier, Vec<u8>) {
    let base_zip = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.zip\"\n";
    let world = CaskWorld::stable(&cask_toml(base_zip), "v1.0.0", "1.0.0", false);
    let arm_bin = macho(ReleaseTarget::MacosArm64);
    (world, FakeVerifier::default(), arm_bin)
}

#[test]
fn zip_rejects_non_executable_cf_bundle_executable() -> Result<(), Box<dyn Error>> {
    let (mut world, verifier, arm_bin) = zip_world();
    for mode in [0o644_u32, 0o611_u32] {
        world.replace_zip(
            20,
            zip_bundle(&[
                ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
                code_resources_entry(),
                ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(mode)),
            ]),
        );
        assert!(
            matches!(
                world.run(
                    UpdateMode::Schedule,
                    &Existing::Absent,
                    &verifier,
                    &Limits::RELEASE
                ),
                Err(UpdateError::Archive {
                    failure: ArchiveError::NotExecutable,
                    ..
                })
            ),
            "{mode:o}"
        );
    }

    let no_unix_mode = zip_custom(|writer| {
        let plain_opts = SimpleFileOptions::default().unix_permissions(0o644);
        writer
            .start_file("Widget.app/Contents/Info.plist", plain_opts)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(INFO_PLIST)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .start_file(
                "Widget.app/Contents/_CodeSignature/CodeResources",
                plain_opts,
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(bundle::CODE_RESOURCES)
            .unwrap_or_else(|e| unreachable!("{e}"));
        let zero_opts = SimpleFileOptions::default().external_attributes(0);
        writer
            .start_file("Widget.app/Contents/MacOS/widget", zero_opts)
            .unwrap_or_else(|e| unreachable!("{e}"));
        writer
            .write_all(&arm_bin)
            .unwrap_or_else(|e| unreachable!("{e}"));
    });
    let mut probe = ZipArchive::new(Cursor::new(&no_unix_mode))?;
    assert!(
        probe
            .by_name("Widget.app/Contents/MacOS/widget")?
            .unix_mode()
            .is_none()
    );
    world.replace_zip(20, no_unix_mode);
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::NotExecutable,
            ..
        })
    ));

    world.replace_zip(
        20,
        zip_bundle(&[
            ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
            code_resources_entry(),
            ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(0o644)),
            ("Widget.app/Contents/MacOS/helper", &arm_bin, Some(0o755)),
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
            failure: ArchiveError::NotExecutable,
            ..
        })
    ));
    Ok(())
}

#[test]
fn zip_accepts_owner_executable_cf_bundle_executable_with_non_exec_resources() {
    let (mut world, verifier, arm_bin) = zip_world();
    let helper = std::fs::read(data("macho/hello-aarch64-apple-darwin-ld64"))
        .unwrap_or_else(|e| unreachable!("{e}"));
    world.replace_zip(
        20,
        zip_bundle(&[
            ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
            code_resources_entry(),
            (
                "Widget.app/Contents/Resources/readme.txt",
                b"hello",
                Some(0o644),
            ),
            ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(0o700)),
        ]),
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

    world.replace_zip(
        20,
        zip_bundle(&[
            ("Widget.app/Contents/Info.plist", INFO_PLIST, Some(0o644)),
            code_resources_entry(),
            ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(0o755)),
            ("Widget.app/Contents/MacOS/helper", &helper, Some(0o644)),
        ]),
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
