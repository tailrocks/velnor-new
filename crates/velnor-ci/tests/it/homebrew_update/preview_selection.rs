// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write;

use velnor_ci::homebrew::{ApiAsset, ApiRelease, Outcome, UpdateError, UpdateMode, UpdateReport};
use velnor_release::homebrew::Existing;
use velnor_release::{HomebrewError, parse_config};

use super::fakes::{FakeSource, FakeVerifier};
use super::world::{SUMS_ID, World, platforms, sha256_hex};

pub(crate) const PREVIEW_COMMIT: &str = "abcdef0123456789abcdef0123456789abcdef01";
pub(crate) const PREVIEW_TAG: &str = "preview-abcdef0123456789abcdef0123456789abcdef01";
pub(crate) const VERSION_ID: u64 = 20;
pub(crate) const COMMIT_ID: u64 = 21;

pub(crate) fn preview_toml(conflict: bool) -> String {
    let stable_conflict = if conflict {
        "conflicts_with = [\"widget-preview\"]\n"
    } else {
        ""
    };
    let preview_conflict = if conflict {
        "conflicts_with = [\"widget\"]\n"
    } else {
        ""
    };
    format!(
        "schema = 1\nbot_app = \"acme-tap-bot\"\n\n[[formula]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\ndepends_on = [\"jq\", \"gh\"]\n{stable_conflict}\n[formula.platforms]\n{}\n[[formula]]\nname = \"widget-preview\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{{{ commit }}}}\"\nbin = \"widget\"\ndepends_on = [\"jq\", \"gh\"]\n{preview_conflict}channel = \"preview\"\n\n[formula.platforms]\n{}",
        platforms("widget"),
        platforms("widget"),
    )
}

pub(crate) fn preview_widget(commit: &str, preview_ver: &str, with_conflict: bool) -> World {
    let parsed = parse_config(&preview_toml(with_conflict)).unwrap_or_else(|e| unreachable!("{e}"));
    let formula = parsed.formulas[1].clone();
    let tag = format!("preview-{commit}");
    let mut world = World::new(formula, &tag, "0.7.0");
    world.release.prerelease = true;
    world.release.name = Some(preview_ver.to_owned());
    world.commits = vec![commit.to_owned()];
    world.files.insert(
        "Cargo.toml".to_owned(),
        "[package]\nname = \"widget\"\ndescription = \"Build and ship widgets fast.\"\nhomepage = \"https://github.com/acme/widget\"\nlicense = \"Apache-2.0\"\n".to_owned(),
    );
    let ver_bytes = format!("{preview_ver}\n").into_bytes();
    let commit_bytes = format!("{commit}\n").into_bytes();
    world.bodies.insert(VERSION_ID, ver_bytes.clone());
    world.bodies.insert(COMMIT_ID, commit_bytes.clone());
    world.release.assets.push(ApiAsset {
        id: VERSION_ID,
        name: "VERSION".to_owned(),
    });
    world.release.assets.push(ApiAsset {
        id: COMMIT_ID,
        name: "COMMIT".to_owned(),
    });
    let mut sums = String::from_utf8(world.bodies[&SUMS_ID].clone()).unwrap_or_default();
    let _ = writeln!(sums, "{}  VERSION", sha256_hex(&ver_bytes));
    let _ = writeln!(sums, "{}  COMMIT", sha256_hex(&commit_bytes));
    world.bodies.insert(SUMS_ID, sums.into_bytes());
    world
}

pub(super) fn candidate_release(
    id_base: u64,
    commit: &str,
    version_text: &str,
    source: &mut FakeSource,
    base_world: &World,
) -> ApiRelease {
    let tag = format!("preview-{commit}");
    let ver_bytes = format!("{version_text}\n").into_bytes();
    let commit_bytes = format!("{commit}\n").into_bytes();
    let ver_id = id_base;
    let commit_id = id_base + 1;
    source.assets.insert(ver_id, ver_bytes);
    source.assets.insert(commit_id, commit_bytes);
    source.commits.push(commit.to_owned());
    let mut assets = base_world.release.assets.clone();
    for asset in &mut assets {
        if asset.name == "VERSION" {
            asset.id = ver_id;
        } else if asset.name == "COMMIT" {
            asset.id = commit_id;
        }
    }
    ApiRelease {
        tag_name: tag,
        name: Some(version_text.to_owned()),
        draft: false,
        prerelease: true,
        assets,
    }
}

#[test]
fn preview_assets_are_verified_against_the_commit() {
    let world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.12+abcdef0", true);
    let mut source = world.source();
    source.default_branch = "trunk".to_owned();
    let verifier = FakeVerifier::default();

    let report = world
        .run(UpdateMode::Schedule, &Existing::Absent, &source, &verifier)
        .unwrap_or_else(|e| unreachable!("{e}"));
    let Outcome::Updated(updated) = report.outcome else {
        panic!("expected update, got {report:?}");
    };
    assert_eq!(updated.version.to_string(), "0.7.0-preview.12+abcdef0");
    assert_eq!(report.skips, Vec::<String>::new());

    let names = verifier.names();
    assert!(names.contains(&"VERSION".to_owned()));
    assert!(names.contains(&"COMMIT".to_owned()));
    assert!(names.contains(&"SHA256SUMS".to_owned()));
    for seen in verifier.seen.borrow().iter() {
        assert_eq!(seen.source, "acme/widget");
        assert_eq!(seen.signer, ".github/workflows/preview.yml");
        assert_eq!(seen.source_ref, "refs/heads/trunk");
        assert_eq!(seen.commit, PREVIEW_COMMIT);
    }

    let existing =
        Existing::classify(&updated.text, &world.formula).unwrap_or_else(|e| unreachable!("{e}"));
    let rerun = world
        .run(
            UpdateMode::Schedule,
            &existing,
            &source,
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(rerun.outcome, Outcome::Unchanged);
}

#[test]
fn schedule_picks_highest_authenticated_order_key_and_rejects_renamed_title() {
    let base_world = preview_widget(PREVIEW_COMMIT, "0.8.0-preview.1+abcdef0", false);
    let entries = [
        ("1111111", "0.7.0-preview.8+1111111"),
        ("2222222", "0.7.0-preview.9+2222222"),
        ("3333333", "0.7.0-preview.10+3333333"),
        ("4444444", "0.7.0-preview.99+4444444"),
        ("abcdef0", "0.8.0-preview.1+abcdef0"),
    ];
    let mut source = base_world.source();
    source.commits.clear();
    let mut releases = Vec::new();
    for (idx, (prefix, ver)) in entries.into_iter().enumerate() {
        let sha = format!("{prefix}{}", "0".repeat(33));
        let full = if idx == 4 {
            PREVIEW_COMMIT.to_owned()
        } else {
            sha
        };
        releases.push(candidate_release(
            100 + (idx as u64) * 10,
            &full,
            ver,
            &mut source,
            &base_world,
        ));
    }
    source.releases = releases;
    let first = base_world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &source,
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(matches!(
        &first.outcome,
        Outcome::Updated(u) if u.version.to_string() == "0.8.0-preview.1+abcdef0"
    ));

    source.calls.borrow_mut().clear();
    source.releases.reverse();
    source.commits.reverse();
    source.commits.push(PREVIEW_COMMIT.to_owned());
    let reversed = base_world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &source,
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert!(matches!(
        &reversed.outcome,
        Outcome::Updated(u) if u.version.to_string() == "0.8.0-preview.1+abcdef0"
    ));

    source.calls.borrow_mut().clear();
    if let Some(winner) = source
        .releases
        .iter_mut()
        .find(|r| r.tag_name == PREVIEW_TAG)
    {
        winner.name = Some("0.6.0-preview.1+abcdef0".to_owned());
    }
    let renamed = base_world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &source,
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected PreviewTitleMismatch"));
    assert!(matches!(renamed, UpdateError::PreviewTitleMismatch { .. }));
}

#[test]
fn schedule_reports_tie_lexically_and_merges_legacy_skips() {
    let base_world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.10+abcdef0", false);
    let sha_a = "aaaaaaa0123456789abcdef0123456789abcdef0".to_owned();
    let sha_b = "bbbbbbb0123456789abcdef0123456789abcdef0".to_owned();
    let mut source = base_world.source();
    source.commits.clear();
    let rel_b = candidate_release(
        200,
        &sha_b,
        "0.7.0-preview.10+bbbbbbb",
        &mut source,
        &base_world,
    );
    let rel_a = candidate_release(
        210,
        &sha_a,
        "0.7.0-preview.10+aaaaaaa",
        &mut source,
        &base_world,
    );
    source.releases = vec![rel_b.clone(), rel_a.clone()];
    let tie_one = base_world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &source,
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected PreviewVersionTie"));
    let expected = format!(
        "releases preview-{sha_a} and preview-{sha_b} of acme/widget tie at 0.7.0-preview.10"
    );
    assert_eq!(tie_one.to_string(), expected);

    source.calls.borrow_mut().clear();
    source.releases = vec![rel_a, rel_b];
    source.commits.reverse();
    let tie_two = base_world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &source,
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected PreviewVersionTie"));
    assert_eq!(tie_two.to_string(), expected);

    let mut legacy = base_world.release.clone();
    legacy.tag_name = format!("preview-{}", "1".repeat(40));
    legacy.assets.retain(|a| a.name != "VERSION");
    let mut mixed_source = base_world.source();
    mixed_source.releases = vec![legacy.clone(), base_world.release.clone()];
    let report = base_world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &mixed_source,
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        report.skips,
        vec![format!(
            "skip widget-preview {}: missing VERSION",
            legacy.tag_name
        )]
    );
    assert!(matches!(report.outcome, Outcome::Updated(_)));

    mixed_source.releases = vec![legacy.clone()];
    let all_skipped = base_world
        .run(
            UpdateMode::Schedule,
            &Existing::Absent,
            &mixed_source,
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(all_skipped.outcome, Outcome::Skipped);
    assert_eq!(
        all_skipped.skips,
        vec![format!(
            "skip widget-preview {}: missing VERSION",
            legacy.tag_name
        )]
    );
}

#[test]
fn dispatch_skips_lower_key_and_verify_refuses_it() {
    let world = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.9+abcdef0", false);
    let served = "preview-0000000123456789abcdef0123456789abcdef01";
    let existing_text = format!(
        "class WidgetPreview < Formula\n  version \"0.7.0-preview.10+0000000\"\n  url \"https://github.com/acme/widget/releases/download/{served}/widget-x86_64-unknown-linux-musl.tar.gz\"\nend\n"
    );
    let existing =
        Existing::classify(&existing_text, &world.formula).unwrap_or_else(|e| unreachable!("{e}"));

    let dispatch: UpdateReport = world
        .run(
            UpdateMode::Dispatch(PREVIEW_TAG),
            &existing,
            &world.source(),
            &FakeVerifier::default(),
        )
        .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(dispatch.outcome, Outcome::Skipped);
    assert_eq!(
        dispatch.skips,
        vec![format!(
            "skip widget-preview {PREVIEW_TAG}: the tap already serves 0.7.0-preview.10+0000000"
        )]
    );

    let verify_err = world
        .run(
            UpdateMode::Verify(PREVIEW_TAG),
            &existing,
            &world.source(),
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected Downgrade"));
    assert!(matches!(
        verify_err,
        UpdateError::Homebrew(HomebrewError::Downgrade { .. })
    ));

    let same_key = preview_widget(PREVIEW_COMMIT, "0.7.0-preview.10+abcdef0", false);
    let same_err = same_key
        .run(
            UpdateMode::Dispatch(PREVIEW_TAG),
            &existing,
            &same_key.source(),
            &FakeVerifier::default(),
        )
        .err()
        .unwrap_or_else(|| unreachable!("expected SameVersionChanged"));
    assert!(matches!(
        same_err,
        UpdateError::Homebrew(HomebrewError::SameVersionChanged { .. })
    ));
}
