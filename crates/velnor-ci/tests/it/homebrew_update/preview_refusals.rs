// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::{Outcome, UpdateError, UpdateMode};
use velnor_ci::homebrew_verify::verify_formula;
use velnor_release::homebrew::{Existing, FormulaVersion, Version};
use velnor_release::{HomebrewError, HomebrewKind, PreviewVersion, ReleaseTarget, parse_config};

use super::fakes::FakeVerifier;
use super::preview_selection::{
    COMMIT_ID, PREVIEW_COMMIT, PREVIEW_TAG, VERSION_ID, preview_toml, preview_widget,
};
use super::world::{COMMIT, SUMS_ID, World, sha256_hex};

#[test]
fn channel_switches_fail_in_both_directions_with_no_candidate() {
    let parsed = parse_config(&preview_toml(false)).unwrap_or_else(|e| unreachable!("{e}"));
    let stable_cfg = parsed.formulas[0].clone();
    let preview_cfg = parsed.formulas[1].clone();

    let preview_existing_text = format!(
        "class WidgetPreview < Formula\n  version \"0.7.0-preview.12+abcdef0\"\n  url \"https://github.com/acme/widget/releases/download/{PREVIEW_TAG}/widget-x86_64-unknown-linux-musl.tar.gz\"\nend\n"
    );
    let preview_existing = Existing::classify(&preview_existing_text, &stable_cfg)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let mut stable_world = World::new(stable_cfg, "v0.7.0", "0.7.0");
    stable_world.files.insert(
        "Cargo.toml".to_owned(),
        "[package]\nname = \"widget\"\ndescription = \"W.\"\nhomepage = \"https://example.test\"\nlicense = \"MIT\"\n".to_owned(),
    );
    let to_stable = stable_world
        .run(
            UpdateMode::Dispatch("v0.7.0"),
            &preview_existing,
            &stable_world.source(),
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected ChannelChanged"));
    assert_eq!(
        to_stable,
        UpdateError::Homebrew(HomebrewError::ChannelChanged {
            kind: HomebrewKind::Formula,
            formula: "widget".to_owned(),
        })
    );
    let to_stable_msg = to_stable.to_string();
    assert!(
        to_stable_msg.contains("formula ") && !to_stable_msg.contains("cask "),
        "{to_stable_msg}"
    );

    let stable_existing_text = "class Widget < Formula\n  url \"https://github.com/acme/widget/releases/download/v0.7.0/widget-x86_64-unknown-linux-musl.tar.gz\"\nend\n";
    let stable_existing = Existing::classify(stable_existing_text, &preview_cfg)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let preview_world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", false);
    let to_preview = preview_world
        .run(
            UpdateMode::Schedule,
            &stable_existing,
            &preview_world.source(),
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected ChannelChanged"));
    assert_eq!(
        to_preview,
        UpdateError::Homebrew(HomebrewError::ChannelChanged {
            kind: HomebrewKind::Formula,
            formula: "widget-preview".to_owned(),
        })
    );
    let to_preview_msg = to_preview.to_string();
    assert!(
        to_preview_msg.contains("formula ") && !to_preview_msg.contains("cask "),
        "{to_preview_msg}"
    );
}

#[test]
fn preview_refuses_bad_attestations_and_commits() {
    let base = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", false);

    let wrong_ref = FakeVerifier {
        trusted_ref: Some("refs/tags/other".to_owned()),
        ..FakeVerifier::default()
    };
    assert!(matches!(
        base.run(UpdateMode::Schedule, &Existing::Absent, &base.source(), &wrong_ref),
        Err(UpdateError::Attestation { archive, .. }) if archive == "VERSION"
    ));

    let reject_sums = FakeVerifier {
        reject: Some("SHA256SUMS".to_owned()),
        ..FakeVerifier::default()
    };
    assert!(matches!(
        base.run(UpdateMode::Schedule, &Existing::Absent, &base.source(), &reject_sums),
        Err(UpdateError::Attestation { archive, .. }) if archive == "SHA256SUMS"
    ));

    let mut wrong_tag_commit = base.source();
    wrong_tag_commit.commits = vec![COMMIT.to_owned()];
    assert!(matches!(
        base.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &wrong_tag_commit,
            &FakeVerifier::default()
        ),
        Err(UpdateError::PreviewTagWrongCommit { .. })
    ));

    let mut moved_tag = base.source();
    moved_tag.commits = vec![PREVIEW_COMMIT.to_owned(), COMMIT.to_owned()];
    let moved_err = base
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &moved_tag,
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected TagMoved"));
    assert!(matches!(
        moved_err,
        UpdateError::TagMoved {
            kind: HomebrewKind::Formula,
            ..
        }
    ));
    let moved_msg = moved_err.to_string();
    assert!(
        moved_msg.contains("while the formula was rendered") && !moved_msg.contains("cask"),
        "{moved_msg}"
    );

    let mut missing_ref = base.source();
    missing_ref.commits.clear();
    assert!(matches!(
        base.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &missing_ref,
            &FakeVerifier::default()
        ),
        Err(UpdateError::Ci(_))
    ));

    let mut wrong_commit_file = base.clone();
    wrong_commit_file.bodies.insert(
        COMMIT_ID,
        b"1111111111111111111111111111111111111111\nline2\n".to_vec(),
    );
    let commit_err = wrong_commit_file
        .run(
            UpdateMode::Dispatch(PREVIEW_TAG),
            &Existing::Absent,
            &wrong_commit_file.source(),
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected PreviewCommitMismatch"));
    assert!(matches!(
        commit_err,
        UpdateError::PreviewCommitMismatch { .. }
    ));
    assert!(!commit_err.to_string().contains('\n'));
}

#[test]
fn preview_refuses_bad_titles_duplicates_and_digests() {
    let base = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", false);

    let mut none_title = base.clone();
    none_title.release.name = None;
    assert!(matches!(
        none_title.run(
            UpdateMode::Dispatch(PREVIEW_TAG),
            &Existing::Absent,
            &none_title.source(),
            &FakeVerifier::default()
        ),
        Err(UpdateError::PreviewTitleMismatch { .. })
    ));

    let mut dup_version = base.clone();
    let version_asset = dup_version
        .release
        .assets
        .iter()
        .find(|a| a.name == "VERSION")
        .unwrap_or_else(|| unreachable!("missing VERSION asset"))
        .clone();
    dup_version.release.assets.push(version_asset);
    assert!(matches!(
        dup_version.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &dup_version.source(),
            &FakeVerifier::default()
        ),
        Err(UpdateError::DuplicateReleaseAsset { asset }) if asset == "VERSION"
    ));

    let mut bad_digest = base.clone();
    let arm_id = bad_digest.id_of(ReleaseTarget::MacosArm64);
    bad_digest.bodies.insert(arm_id, b"tampered".to_vec());
    assert!(matches!(
        bad_digest.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &bad_digest.source(),
            &FakeVerifier::default()
        ),
        Err(UpdateError::DigestMismatch { .. })
    ));

    let mut multiline_ver = base.clone();
    multiline_ver
        .bodies
        .insert(VERSION_ID, b"0.7.0-preview.12+abcdef0\nextra\n".to_vec());
    assert!(matches!(
        multiline_ver.run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &multiline_ver.source(),
            &FakeVerifier::default()
        ),
        Err(UpdateError::PreviewVersionAsset { .. })
    ));
    let _ = sha256_hex(b"");
    let _ = SUMS_ID;
}

#[test]
fn preview_draft_and_non_prerelease_are_ignored_in_schedule_and_refused_in_dispatch() {
    for (draft, prerelease) in [(true, true), (false, false)] {
        let mut world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", false);
        world.release.draft = draft;
        world.release.prerelease = prerelease;
        let sched = world
            .run(
                UpdateMode::Schedule,
                &Existing::Absent,
                &world.source(),
                &FakeVerifier::default(),
            )
            .unwrap_or_else(|e| unreachable!("{e}"));
        assert_eq!(sched.outcome, Outcome::NoMatchingRelease);

        let disp = world
            .run(
                UpdateMode::Dispatch(PREVIEW_TAG),
                &Existing::Absent,
                &world.source(),
                &FakeVerifier::default(),
            )
            .err()
            .unwrap_or_else(|| unreachable!("expected refusal for draft/non-prerelease"));
        if draft {
            assert!(matches!(disp, UpdateError::ReleaseIsDraft { .. }));
        } else {
            assert!(matches!(disp, UpdateError::ReleaseIsNotPrerelease { .. }));
        }
    }
}

#[test]
fn sentinel_base_first_stable_release_updates_and_verifies() {
    let world = World::taskrock();
    let sentinel = "class Taskrock < Formula\n  version \"0.0.0\"\n  url \"https://example.invalid/placeholder.tar.gz\"\n  disable! date: \"2026-01-01\", because: :unmaintained\nend\n";
    let existing =
        Existing::classify(sentinel, &world.formula).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(existing, Existing::Sentinel);

    let report = world
        .run(
            UpdateMode::Schedule,
            &existing,
            &world.source(),
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    let Outcome::Updated(updated) = report.outcome else {
        unreachable!("expected update over sentinel");
    };
    let verified = verify_formula(
        &world.formula,
        &world.tap,
        Some(sentinel),
        &updated.text,
        &world.source(),
        &FakeVerifier::default(),
    )
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        verified.version,
        FormulaVersion::Stable(Version {
            major: 0,
            minor: 4,
            patch: 1,
        })
    );

    let preview = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", false);
    let prev_existing =
        Existing::classify(sentinel, &preview.formula).unwrap_or_else(|e| unreachable!("{e}"));
    let prev_report = preview
        .run(
            UpdateMode::Schedule,
            &prev_existing,
            &preview.source(),
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    let expected_ver =
        PreviewVersion::parse("0.7.0-preview.12+abcdef0").unwrap_or_else(|e| unreachable!("{e}"));
    assert!(matches!(
        prev_report.outcome,
        Outcome::Updated(u) if u.version == FormulaVersion::Preview(expected_ver)
    ));
}
