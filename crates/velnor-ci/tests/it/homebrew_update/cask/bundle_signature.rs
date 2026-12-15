// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::{Limits, Outcome, UpdateError, UpdateMode};
use velnor_ci::macho::MachoError;
use velnor_release::homebrew::Existing;

use super::super::fakes::FakeVerifier;
use super::cask_toml;
use super::world::{CaskWorld, INFO_PLIST, zip_bundle};
use crate::macho::bundle::{self, BundleImage, Entitlements};

fn world_with(image: &[u8], info: &[u8], resources: Option<&[u8]>) -> CaskWorld {
    let block = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.zip\"\n";
    let mut world = CaskWorld::stable(&cask_toml(block), "v1.0.0", "1.0.0", false);
    let mut entries = vec![
        ("Widget.app/Contents/Info.plist", info, Some(0o644)),
        ("Widget.app/Contents/MacOS/widget", image, Some(0o755)),
    ];
    if let Some(resources) = resources {
        entries.push((
            "Widget.app/Contents/_CodeSignature/CodeResources",
            resources,
            Some(0o644),
        ));
    }
    world.replace_zip(20, zip_bundle(&entries));
    world
}

fn run(world: &CaskWorld) -> Result<Outcome, UpdateError> {
    world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &FakeVerifier::default(),
            &Limits::RELEASE,
        )
        .map(|report| report.outcome)
}

fn extended() -> BundleImage {
    bundle::image(INFO_PLIST, bundle::CODE_RESOURCES, Entitlements::XmlAndDer)
}

fn assert_malformed(world: &CaskWorld, needle: &str) {
    let error = run(world).err().unwrap_or_else(|| unreachable!("accepted"));
    match error {
        UpdateError::Macho {
            failure: MachoError::SignatureMalformed { reason },
            ..
        } => assert!(reason.contains(needle), "{reason} should mention {needle}"),
        other => unreachable!("{other:?}"),
    }
}

#[test]
fn signed_app_bundles_accept_authenticated_slots_without_or_with_entitlements() {
    for entitlements in [Entitlements::None, Entitlements::XmlAndDer] {
        let image = bundle::bytes(INFO_PLIST, bundle::CODE_RESOURCES, entitlements);
        let world = world_with(&image, INFO_PLIST, Some(bundle::CODE_RESOURCES));
        assert!(
            matches!(run(&world), Ok(Outcome::Updated(_))),
            "{entitlements:?}"
        );
    }
}

#[test]
fn signed_app_bundles_refuse_stale_external_and_embedded_digests() {
    let mut changed_info = INFO_PLIST.to_vec();
    changed_info.extend_from_slice(b"\n");
    let cases = [
        (
            "Info.plist",
            world_with(
                &extended().into_bytes(),
                &changed_info,
                Some(bundle::CODE_RESOURCES),
            ),
            "Info.plist digest does not match",
        ),
        (
            "CodeResources",
            world_with(&extended().into_bytes(), INFO_PLIST, Some(b"changed")),
            "CodeResources digest does not match",
        ),
        (
            "requirements",
            world_with(
                &extended().with_stale_blob_digest(2).into_bytes(),
                INFO_PLIST,
                Some(bundle::CODE_RESOURCES),
            ),
            "requirements digest does not match",
        ),
        (
            "XML entitlements",
            world_with(
                &extended().with_stale_blob_digest(5).into_bytes(),
                INFO_PLIST,
                Some(bundle::CODE_RESOURCES),
            ),
            "XML entitlements digest does not match",
        ),
        (
            "DER entitlements",
            world_with(
                &extended().with_stale_blob_digest(7).into_bytes(),
                INFO_PLIST,
                Some(bundle::CODE_RESOURCES),
            ),
            "DER entitlements digest does not match",
        ),
    ];
    for (_name, world, needle) in cases {
        assert_malformed(&world, needle);
    }
}

#[test]
fn signed_app_bundles_require_info_resources_and_entitlement_slot_links() {
    let missing_resources = world_with(&extended().into_bytes(), INFO_PLIST, None);
    assert_malformed(
        &missing_resources,
        "CodeResources slot names a file the app bundle does not hold",
    );

    for (slot, needle) in [
        (1, "Info.plist has no special-slot digest"),
        (3, "CodeResources has no special-slot digest"),
        (5, "XML entitlements blob has no special-slot digest"),
        (7, "DER entitlements blob has no special-slot digest"),
    ] {
        let world = world_with(
            &extended().without_slot(slot).into_bytes(),
            INFO_PLIST,
            Some(bundle::CODE_RESOURCES),
        );
        assert_malformed(&world, needle);
    }

    for slot in [5, 7] {
        let world = world_with(
            &extended().without_blob(slot).into_bytes(),
            INFO_PLIST,
            Some(bundle::CODE_RESOURCES),
        );
        assert_malformed(&world, "slot names a blob the signature does not hold");
    }
}

#[test]
fn signed_app_bundles_validate_entitlement_blob_magics_independently_of_digests() {
    for slot in [5, 7] {
        let world = world_with(
            &extended().with_wrong_blob_magic(slot).into_bytes(),
            INFO_PLIST,
            Some(bundle::CODE_RESOURCES),
        );
        assert_malformed(&world, "has magic");
    }
}
