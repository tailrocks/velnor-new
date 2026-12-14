// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::{Outcome, UpdateError, UpdateMode};
use velnor_release::HomebrewError;
use velnor_release::homebrew::Existing;

use super::fakes::FakeVerifier;
use super::preview_selection::{PREVIEW_COMMIT, PREVIEW_TAG, candidate_release, preview_widget};

#[test]
fn schedule_fails_on_forged_unattested_and_unparseable_version_beside_older_preview() {
    let base_world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.5+abcdef0", false);
    let sha_old = "11111110123456789abcdef0123456789abcdef0".to_owned();
    let sha_bad = "22222220123456789abcdef0123456789abcdef0".to_owned();

    let mut forged = base_world.source();
    forged.commits.clear();
    let old_rel = candidate_release(
        100,
        &sha_old,
        "0.7.0-preview.5+1111111",
        &mut forged,
        &base_world,
    );
    let mut forged_rel = candidate_release(
        200,
        &sha_bad,
        "0.7.0-preview.99+aaaaaaa",
        &mut forged,
        &base_world,
    );
    forged_rel.name = Some("0.7.0-preview.99+aaaaaaa".to_owned());
    forged.releases = vec![old_rel.clone(), forged_rel];
    let forged_err = base_world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &forged,
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("forged VERSION commit prefix must fail"));
    assert!(
        matches!(forged_err, UpdateError::PreviewVersionAsset { .. }),
        "{forged_err}"
    );

    let mut unparseable = base_world.source();
    unparseable.commits.clear();
    let old_rel2 = candidate_release(
        100,
        &sha_old,
        "0.7.0-preview.5+1111111",
        &mut unparseable,
        &base_world,
    );
    let bad_rel = candidate_release(
        200,
        &sha_bad,
        "not-a-preview",
        &mut unparseable,
        &base_world,
    );
    unparseable.releases = vec![old_rel2, bad_rel];
    let parse_err = base_world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &unparseable,
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("unparseable VERSION asset must fail"));
    assert!(
        matches!(parse_err, UpdateError::PreviewVersionAsset { .. }),
        "{parse_err}"
    );

    let mut attested = base_world.source();
    attested.commits.clear();
    let old_rel3 = candidate_release(
        100,
        &sha_old,
        "0.7.0-preview.5+1111111",
        &mut attested,
        &base_world,
    );
    let next_rel = candidate_release(
        200,
        &sha_bad,
        "0.7.0-preview.6+2222222",
        &mut attested,
        &base_world,
    );
    attested.releases = vec![old_rel3, next_rel];
    let reject_ver = FakeVerifier {
        reject: Some("VERSION".to_owned()),
        ..FakeVerifier::default()
    };
    let attest_err = base_world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &attested,
            &reject_ver,
        )
        .err()
        .unwrap_or_else(|| unreachable!("unattested VERSION must fail"));
    assert!(
        matches!(attest_err, UpdateError::Attestation { ref archive, .. } if archive == "VERSION"),
        "{attest_err}"
    );
}

#[test]
fn schedule_skips_missing_commit_sums_or_legacy_both_and_dispatch_refuses() {
    for (removed, expected_missing) in [
        (&["COMMIT"][..], "COMMIT"),
        (&["SHA256SUMS"][..], "SHA256SUMS"),
        (&["VERSION", "COMMIT"][..], "VERSION"),
    ] {
        let mut world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", false);
        world
            .release
            .assets
            .retain(|asset| !removed.contains(&asset.name.as_str()));

        let sched = world
            .run(
                UpdateMode::Schedule,
                &Existing::Absent,
                &world.source(),
                &FakeVerifier::default(),
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(sched.outcome, Outcome::Skipped);
        assert_eq!(
            sched.skips,
            vec![format!(
                "skip widget-preview {PREVIEW_TAG}: missing {expected_missing}"
            )]
        );

        let disp = world
            .run(
                UpdateMode::Dispatch(PREVIEW_TAG),
                &Existing::Absent,
                &world.source(),
                &FakeVerifier::default(),
            )
            .err()
            .unwrap_or_else(|| unreachable!("expected MissingAsset"));
        assert_eq!(
            disp,
            UpdateError::MissingAsset {
                tag: PREVIEW_TAG.to_owned(),
                asset: expected_missing.to_owned(),
            }
        );
    }
}

#[test]
fn schedule_refuses_preview_downgrade() {
    let world = preview_widget(PREVIEW_COMMIT, "0.8.0-preview.1+abcdef0", false);
    let served = "preview-0000000123456789abcdef0123456789abcdef01";
    let existing_text = format!(
        "class WidgetPreview < Formula\n  version \"0.8.0-preview.2+0000000\"\n  url \"https://github.com/acme/widget/releases/download/{served}/widget-x86_64-unknown-linux-musl.tar.gz\"\nend\n"
    );
    let existing =
        Existing::classify(&existing_text, &world.formula).unwrap_or_else(|e| unreachable!("{e}"));
    let err = world
        .run(
            UpdateMode::Schedule,
            &existing,
            &world.source(),
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("Schedule must refuse downgrade"));
    assert!(
        matches!(err, UpdateError::Homebrew(HomebrewError::Downgrade { .. })),
        "{err}"
    );
}
