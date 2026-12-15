// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::{ArchiveError, Limits, Outcome, UpdateError, UpdateMode};
use velnor_release::homebrew::Existing;

use super::super::fakes::FakeVerifier;
use super::super::world::COMMIT;
use super::cask_toml;
use super::world::{CaskWorld, zip_bundle};
use crate::macho::bundle::{self, Entitlements};

const JACKIN_PLIST: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key>\n  <string>JackinUsage</string>\n</dict>\n</plist>\n";

fn jackin_zip(bundle_dir: &str) -> Vec<u8> {
    let plist_path = format!("{bundle_dir}/Contents/Info.plist");
    let resources_path = format!("{bundle_dir}/Contents/_CodeSignature/CodeResources");
    let bin_path = format!("{bundle_dir}/Contents/MacOS/JackinUsage");
    let arm_bin = bundle::bytes(JACKIN_PLIST, bundle::CODE_RESOURCES, Entitlements::None);
    zip_bundle(&[
        (&plist_path, JACKIN_PLIST, Some(0o644)),
        (&resources_path, bundle::CODE_RESOURCES, Some(0o644)),
        (&bin_path, &arm_bin, Some(0o755)),
    ])
}

#[test]
fn spaced_app_bundle_updates_preview_and_is_idempotent() {
    let preview_block = "[[cask]]\nname = \"jackin-usage-preview\"\nsource = \"acme/jackin\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{ commit }}\"\nchannel = \"preview\"\napp = \"Jackin Usage.app\"\ndesc = \"Usage monitor\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"jackin-usage-macos-arm64.zip\"\n";
    let tag = format!("preview-{COMMIT}");
    let mut world = CaskWorld::stable(
        &cask_toml(preview_block),
        &tag,
        "0.4.0-preview.1+0123456",
        true,
    );
    world.replace_zip(20, jackin_zip("Jackin Usage.app"));

    let verifier = FakeVerifier::default();
    let report = world
        .run(
            UpdateMode::Dispatch(&tag),
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE,
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    let Outcome::Updated(updated) = report.outcome else {
        unreachable!("expected Outcome::Updated");
    };
    assert!(
        updated.text.contains("  app \"Jackin Usage.app\"\n"),
        "{}",
        updated.text
    );

    let existing =
        Existing::classify_cask(&updated.text, &world.cask).unwrap_or_else(|e| unreachable!("{e}"));
    let rerun = world
        .run(
            UpdateMode::Dispatch(&tag),
            &existing,
            &verifier,
            &Limits::RELEASE,
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(matches!(rerun.outcome, Outcome::Unchanged));
}

#[test]
fn spaced_app_bundle_updates_stable_is_idempotent_and_rejects_mismatched_dir() {
    let stable_block = "[[cask]]\nname = \"jackin-usage\"\nsource = \"acme/jackin\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Jackin Usage.app\"\ndesc = \"Usage monitor\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"jackin-usage-{{ version }}-macos-arm64.zip\"\n";
    let mut world = CaskWorld::stable(&cask_toml(stable_block), "v0.4.0", "0.4.0", false);
    world.replace_zip(20, jackin_zip("Jackin Usage.app"));

    let verifier = FakeVerifier::default();
    let report = world
        .run(
            UpdateMode::Dispatch("v0.4.0"),
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE,
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    let Outcome::Updated(updated) = report.outcome else {
        unreachable!("expected Outcome::Updated");
    };
    assert!(
        updated.text.contains("  app \"Jackin Usage.app\"\n"),
        "{}",
        updated.text
    );

    let existing =
        Existing::classify_cask(&updated.text, &world.cask).unwrap_or_else(|e| unreachable!("{e}"));
    let rerun = world
        .run(
            UpdateMode::Dispatch("v0.4.0"),
            &existing,
            &verifier,
            &Limits::RELEASE,
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(matches!(rerun.outcome, Outcome::Unchanged));

    let mut wrong_world = CaskWorld::stable(&cask_toml(stable_block), "v0.4.0", "0.4.0", false);
    wrong_world.replace_zip(20, jackin_zip("JackinUsage.app"));
    let err = wrong_world
        .run(
            UpdateMode::Dispatch("v0.4.0"),
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE,
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected MissingInfoPlist"));
    assert!(
        matches!(
            err,
            UpdateError::Archive {
                failure: ArchiveError::MissingInfoPlist,
                ..
            }
        ),
        "{err:?}"
    );
}
