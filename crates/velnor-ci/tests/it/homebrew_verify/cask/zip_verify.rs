// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io::Write;

use velnor_ci::homebrew::{ApiAsset, ApiRelease, ArchiveError, UpdateError};
use velnor_ci::homebrew_verify::{HomebrewVerifyError, verify_cask};
use velnor_release::{CaskConfig, TapRepo, parse_config};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

use super::fixture::{cask_doc, render_for_cask};
use crate::homebrew_update::fakes::{FakeSource, FakeVerifier};
use crate::homebrew_update::world::{COMMIT, SUMS_ID, sha256_hex};
use crate::macho::bundle::{self, Entitlements};

const INFO_PLIST: &[u8] = b"<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n<plist version=\"1.0\">\n<dict>\n  <key>CFBundleExecutable</key>\n  <string>widget</string>\n</dict>\n</plist>\n";

fn zip_cask_bytes(mode: u32) -> Vec<u8> {
    let arm_bin = bundle::bytes(INFO_PLIST, bundle::CODE_RESOURCES, Entitlements::None);
    let mut writer = ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let plist_opts = SimpleFileOptions::default().unix_permissions(0o644);
    writer
        .start_file("Widget.app/Contents/Info.plist", plist_opts)
        .unwrap_or_else(|e| unreachable!("{e}"));
    writer
        .write_all(INFO_PLIST)
        .unwrap_or_else(|e| unreachable!("{e}"));
    writer
        .start_file(
            "Widget.app/Contents/_CodeSignature/CodeResources",
            plist_opts,
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    writer
        .write_all(bundle::CODE_RESOURCES)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let bin_opts = SimpleFileOptions::default().unix_permissions(mode);
    writer
        .start_file("Widget.app/Contents/MacOS/widget", bin_opts)
        .unwrap_or_else(|e| unreachable!("{e}"));
    writer
        .write_all(&arm_bin)
        .unwrap_or_else(|e| unreachable!("{e}"));
    writer
        .finish()
        .unwrap_or_else(|e| unreachable!("{e}"))
        .into_inner()
}

fn zip_source(payload: Vec<u8>) -> (CaskConfig, FakeSource, String) {
    let toml = cask_doc(
        "[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\ndesc = \"Widget app\"\nhomepage = \"https://acme.example\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-{{ version }}-arm64.zip\"\n",
    );
    let cask = parse_config(&toml)
        .unwrap_or_else(|e| unreachable!("{e}"))
        .casks
        .swap_remove(0);
    let asset_name = "widget-1.0.0-arm64.zip";
    let head = render_for_cask(&cask, "v1.0.0", "1.0.0", &payload);
    let sums = format!("{}  {asset_name}\n", sha256_hex(&payload));
    let release = ApiRelease {
        tag_name: "v1.0.0".to_owned(),
        name: Some("v1.0.0".to_owned()),
        draft: false,
        prerelease: false,
        assets: vec![
            ApiAsset {
                id: 20,
                name: asset_name.to_owned(),
            },
            ApiAsset {
                id: SUMS_ID,
                name: "SHA256SUMS".to_owned(),
            },
        ],
    };
    let source = FakeSource {
        releases: vec![release],
        default_branch: "main".to_owned(),
        assets: BTreeMap::from([(20, payload), (SUMS_ID, sums.into_bytes())]),
        files: BTreeMap::new(),
        commits: vec![COMMIT.to_owned()],
        answer_as: None,
        calls: RefCell::new(Vec::new()),
    };
    (cask, source, head)
}

#[test]
fn verify_cask_enforces_zip_entry_point_execute_permission() {
    let tap = TapRepo::parse("acme/homebrew-tools").unwrap_or_else(|| unreachable!());
    let (cask, ok_source, ok_head) = zip_source(zip_cask_bytes(0o755));
    assert!(
        verify_cask(
            &cask,
            &tap,
            None,
            &ok_head,
            &ok_source,
            &FakeVerifier::default(),
        )
        .is_ok()
    );

    let (cask, bad_source, bad_head) = zip_source(zip_cask_bytes(0o644));
    let err = verify_cask(
        &cask,
        &tap,
        None,
        &bad_head,
        &bad_source,
        &FakeVerifier::default(),
    )
    .err()
    .unwrap_or_else(|| unreachable!("expected NotExecutable"));
    assert!(matches!(
        err,
        HomebrewVerifyError::Update { error, .. }
            if matches!(
                &*error,
                UpdateError::Archive {
                    failure: ArchiveError::NotExecutable,
                    ..
                }
            )
    ));
}
