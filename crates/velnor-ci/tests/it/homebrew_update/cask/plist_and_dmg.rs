// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::{ArchiveError, Limits, Outcome, UpdateError, UpdateMode};
use velnor_ci::macho::MachoError;
use velnor_release::homebrew::Existing;

use super::super::fakes::FakeVerifier;
use super::cask_toml;
use super::world::{CaskWorld, dmg_bytes, udif_dmg, udif_mish, udif_plist, zip_bundle};
use crate::macho::bundle::{self, Entitlements};

fn zip_with_plist(plist: &[u8], deployment_target: Option<&str>) -> (CaskWorld, FakeVerifier) {
    let target_line =
        deployment_target.map_or_default(|t| format!("macos_deployment_target = \"{t}\"\n"));
    let toml = format!(
        "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\napp = \"Widget.app\"\n{target_line}desc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.zip\"\n"
    );
    let mut world = CaskWorld::stable(&cask_toml(&toml), "v1.0.0", "1.0.0", false);
    let arm_bin = bundle::bytes(plist, bundle::CODE_RESOURCES, Entitlements::None);
    world.replace_zip(
        20,
        zip_bundle(&[
            ("Widget.app/Contents/Info.plist", plist, Some(0o644)),
            (
                "Widget.app/Contents/_CodeSignature/CodeResources",
                bundle::CODE_RESOURCES,
                Some(0o644),
            ),
            ("Widget.app/Contents/MacOS/widget", &arm_bin, Some(0o755)),
        ]),
    );
    (world, FakeVerifier::default())
}

#[test]
fn info_plist_parses_entities_nested_values_and_enforces_executable_and_minos() {
    let rich_plist = br#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd" [
  <!ELEMENT plist (dict)>
]>
<!-- bundle metadata -->
<plist version="1.0">
<dict>
  <key>CFBundleName</key>
  <string>Widget &amp; Co</string>
  <key>NestedDecoy</key>
  <dict>
    <key>CFBundleExecutable</key>
    <string>decoy</string>
    <key>Items</key>
    <array><string>a</string><dict><key>k</key><true/></dict></array>
  </dict>
  <key>CFBundleExecutable</key>
  <string>widget</string>
  <key>LSMinimumSystemVersion</key>
  <string>11.0.0</string>
</dict>
</plist>
"#;
    let (ok_world, verifier) = zip_with_plist(rich_plist, Some("13.0"));
    assert!(matches!(
        ok_world.run(UpdateMode::Schedule, &Existing::Absent, &verifier, &Limits::RELEASE),
        Ok(report) if matches!(report.outcome, Outcome::Updated(_))
    ));

    for bad_plist in [
        b"bplist00\x00\x01".as_slice(),
        b"not xml",
        b"<plist/>",
        b"<plist><dict><key>CFBundleName</key><string>x</string></dict></plist>",
        b"<plist><dict><key>CFBundleExecutable</key><true/></dict></plist>",
        b"<plist><dict><key>CFBundleExecutable</key><string></string></dict></plist>",
        b"<plist><dict><key>CFBundleExecutable</key><string>../MacOS/widget</string></dict></plist>",
        b"<plist><dict><key>CFBundleExecutable</key><string>sub/widget</string></dict></plist>",
        b"<plist><dict><key>CFBundleExecutable</key><string>a\\b</string></dict></plist>",
        b"<plist><dict><key>CFBundleExecutable</key><string>widget</string><key>CFBundleExecutable</key><string>widget</string></dict></plist>",
        b"<plist><dict><key>CFBundleExecutable</key><string>widget</string><key>LSMinimumSystemVersion</key><string>bad</string></dict></plist>",
        b"<plist><dict><key>CFBundleExecutable</key><string>widget</string><key>LSMinimumSystemVersion</key><string>13</string></dict></plist>",
    ] {
        let (w, v) = zip_with_plist(bad_plist, Some("13.0"));
        assert!(matches!(
            w.run(UpdateMode::Schedule, &Existing::Absent, &v, &Limits::RELEASE),
            Err(UpdateError::Archive { failure: ArchiveError::Malformed, .. })
        ), "{:?}", String::from_utf8_lossy(bad_plist));
    }

    let mismatch =
        b"<plist><dict><key>CFBundleExecutable</key><string>other</string></dict></plist>";
    let (w_mismatch, v_mismatch) = zip_with_plist(mismatch, Some("13.0"));
    assert!(matches!(
        w_mismatch.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &v_mismatch,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::MissingBinary,
            ..
        })
    ));

    let too_new = b"<plist><dict><key>CFBundleExecutable</key><string>widget</string><key>LSMinimumSystemVersion</key><string>15.0</string></dict></plist>";
    let (w_new, v_new) = zip_with_plist(too_new, Some("13.0"));
    assert!(matches!(
        w_new.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &v_new,
            &Limits::RELEASE
        ),
        Err(UpdateError::Macho {
            failure: MachoError::TooNew { .. },
            ..
        })
    ));

    let mut huge =
        b"<plist><dict><key>CFBundleExecutable</key><string>widget</string><key>Pad</key><string>"
            .to_vec();
    huge.extend(std::iter::repeat_n(b'a', (1 << 20) + 1));
    huge.extend_from_slice(b"</string></dict></plist>");
    let (w_huge, v_huge) = zip_with_plist(&huge, Some("13.0"));
    assert!(matches!(
        w_huge.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &v_huge,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::Malformed,
            ..
        })
    ));
}

#[test]
fn dmg_enforces_koly_header_fields_fork_bounds_and_blkx_mish() {
    let base_dmg = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.dmg\"\n";
    let mut world = CaskWorld::stable(&cask_toml(base_dmg), "v1.0.0", "1.0.0", false);
    let verifier = FakeVerifier::default();

    let valid = dmg_bytes(1024);
    let trailer = valid.len() - 512;

    let mut bad_ver = valid.clone();
    bad_ver[trailer + 4..trailer + 8].copy_from_slice(&3_u32.to_be_bytes());
    let mut bad_hdr = valid.clone();
    bad_hdr[trailer + 8..trailer + 12].copy_from_slice(&256_u32.to_be_bytes());
    let mut bad_data = valid.clone();
    bad_data[trailer + 32..trailer + 40].copy_from_slice(&(valid.len() as u64).to_be_bytes());
    let mut overlap_xml = valid.clone();
    overlap_xml[trailer + 216..trailer + 224].copy_from_slice(&0_u64.to_be_bytes());
    let mut empty_xml = valid.clone();
    empty_xml[trailer + 224..trailer + 232].copy_from_slice(&0_u64.to_be_bytes());
    let mut overlap_rsrc = valid.clone();
    overlap_rsrc[trailer + 40..trailer + 48].copy_from_slice(&128_u64.to_be_bytes());
    overlap_rsrc[trailer + 48..trailer + 56].copy_from_slice(&64_u64.to_be_bytes());

    let no_blkx = udif_dmg(
        512,
        b"<?xml version=\"1.0\"?><plist><dict><key>resource-fork</key><dict/></dict></plist>",
    );
    let empty_blkx = udif_dmg(
        512,
        b"<?xml version=\"1.0\"?><plist><dict><key>resource-fork</key><dict><key>blkx</key><array/></dict></plist>",
    );
    let bad_mish_magic = udif_dmg(512, &udif_plist(&[b"notmish"]));
    let mut bad_mish_ver = udif_mish(1, 0, &[(1, 1, 0, 512)]);
    bad_mish_ver[4..8].copy_from_slice(&2_u32.to_be_bytes());
    let bad_mish_ver_dmg = udif_dmg(512, &udif_plist(&[&bad_mish_ver]));
    let oob_chunk = udif_dmg(512, &udif_plist(&[&udif_mish(1, 0, &[(1, 1, 256, 512)])]));
    let truncated_mish = udif_dmg(
        512,
        &udif_plist(&[&udif_mish(1, 0, &[(1, 1, 0, 512)])[..210]]),
    );

    for (label, bytes) in [
        ("koly version", bad_ver),
        ("koly header size", bad_hdr),
        ("data fork past trailer", bad_data),
        ("xml overlapping data fork", overlap_xml),
        ("zero xml length", empty_xml),
        ("rsrc overlapping data fork", overlap_rsrc),
        ("missing blkx", no_blkx),
        ("empty blkx", empty_blkx),
        ("bad mish magic", bad_mish_magic),
        ("bad mish version", bad_mish_ver_dmg),
        ("oob chunk", oob_chunk),
        ("truncated mish", truncated_mish),
    ] {
        world.bodies.insert(20, bytes);
        world.rebuild_sums();
        assert!(
            matches!(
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
            ),
            "{label}"
        );
    }
}

#[test]
fn dmg_enforces_expanded_size_limit_across_mish_chunks() {
    let base_dmg = "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Desktop app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.dmg\"\n";
    let mut world = CaskWorld::stable(&cask_toml(base_dmg), "v1.0.0", "1.0.0", false);
    let verifier = FakeVerifier::default();

    let bomb_mish = udif_mish(3_000_000, 0, &[(0, 3_000_000, 0, 0)]);
    world
        .bodies
        .insert(20, udif_dmg(512, &udif_plist(&[&bomb_mish])));
    world.rebuild_sums();
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::ExpandedTooLarge,
            ..
        })
    ));

    let chunk_bomb_a = udif_mish(1, 0, &[(0, 1_500_000, 0, 0)]);
    let chunk_bomb_b = udif_mish(1, 0, &[(0, 1_500_000, 0, 0)]);
    world.bodies.insert(
        20,
        udif_dmg(512, &udif_plist(&[&chunk_bomb_a, &chunk_bomb_b])),
    );
    world.rebuild_sums();
    assert!(matches!(
        world.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &verifier,
            &Limits::RELEASE
        ),
        Err(UpdateError::Archive {
            failure: ArchiveError::ExpandedTooLarge,
            ..
        })
    ));
}
