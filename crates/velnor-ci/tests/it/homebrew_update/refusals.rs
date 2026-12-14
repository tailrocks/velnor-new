// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::{ArchiveError, UpdateError, UpdateMode};
use velnor_ci::macho::MachoError;
use velnor_release::homebrew::{Existing, FormulaVersion, Version};
use velnor_release::{HomebrewError, HomebrewKind, ReleaseTarget};

use super::fakes::{FakeSource, FakeVerifier, none};
use super::world::{COMMIT, SUMS_ID, World, archive_of, config};

type Change = fn(&mut World);
type Expect = fn(&UpdateError) -> bool;

pub(super) struct Failure {
    pub(super) error: UpdateError,
    pub(super) source: FakeSource,
    pub(super) verifier: FakeVerifier,
}

fn fail(world: &World, source: FakeSource, verifier: FakeVerifier, existing: &Existing) -> Failure {
    match world.run(
        UpdateMode::Dispatch(&world.tag),
        existing,
        &source,
        &verifier,
    ) {
        Err(error) => Failure {
            error,
            source,
            verifier,
        },
        Ok(report) => unreachable!("expected a refusal, got {report:?}"),
    }
}

pub(super) fn refused(world: &World) -> Failure {
    fail(
        world,
        world.source(),
        FakeVerifier::default(),
        &Existing::Absent,
    )
}

pub(super) fn without_calls(failure: &Failure) {
    assert_eq!(failure.source.tag_requests(), 0);
    none(failure.source.asset_requests());
    none(failure.verifier.names());
}

#[test]
fn a_release_that_is_not_a_stable_release_of_the_tag_form_is_refused_before_any_request() {
    let table: [(&str, Change, Expect); 3] = [
        (
            "draft",
            |world| world.release.draft = true,
            |error| matches!(error, UpdateError::ReleaseIsDraft { .. }),
        ),
        (
            "pre-release",
            |world| world.release.prerelease = true,
            |error| matches!(error, UpdateError::ReleaseIsPrerelease { .. }),
        ),
        (
            "outside the tag form",
            |world| world.release.tag_name = "v0.1.2".to_owned(),
            |error| matches!(error, UpdateError::ReleaseTagMismatchesForm { .. }),
        ),
    ];
    for (case, change, expect) in table {
        let mut world = World::velnor_gen();
        change(&mut world);
        let tag = world.release.tag_name.clone();
        let (source, verifier) = (world.source(), FakeVerifier::default());
        let error = world
            .run(
                UpdateMode::Dispatch(&tag),
                &Existing::Absent,
                &source,
                &verifier,
            )
            .err()
            .unwrap_or_else(|| unreachable!("{case}"));
        assert!(expect(&error), "{case}: {error:?}");
        assert_eq!(source.requests_beyond_the_listing(), 0, "{case}");
        assert!(verifier.names().is_empty(), "{case}");
    }
}

#[test]
fn a_release_answered_under_another_tag_is_refused() {
    let world = World::velnor_gen();
    let mut source = world.source();
    source.answer_as = Some("tools-v9.9.9".to_owned());
    let failure = fail(&world, source, FakeVerifier::default(), &Existing::Absent);
    assert_eq!(
        failure.error,
        UpdateError::ReleaseTagDiffers {
            requested: world.tag.clone(),
            found: "tools-v9.9.9".to_owned(),
        }
    );
    without_calls(&failure);
}

#[test]
fn an_attestation_that_does_not_hold_for_the_commit_of_the_tag_refuses_the_release() {
    let world = World::taskrock();
    let rejected = world.name_of(ReleaseTarget::LinuxArm64);
    let verifier = FakeVerifier {
        reject: Some(rejected.clone()),
        ..FakeVerifier::default()
    };
    let failure = fail(&world, world.source(), verifier, &Existing::Absent);
    assert!(
        matches!(&failure.error, UpdateError::Attestation { archive, .. } if *archive == rejected)
    );
    assert_eq!(failure.verifier.names().len(), 3);
    let verifier = FakeVerifier {
        trusted_commit: Some("f".repeat(40)),
        ..FakeVerifier::default()
    };
    let failure = fail(&world, world.source(), verifier, &Existing::Absent);
    assert!(matches!(failure.error, UpdateError::Attestation { .. }));
    assert_eq!(failure.verifier.seen.borrow()[0].commit, COMMIT);
}

#[test]
fn a_tag_that_moves_while_the_formula_is_rendered_leaves_nothing_to_write() {
    let mut world = World::taskrock();
    let moved = "1".repeat(40);
    world.commits = vec![COMMIT.to_owned(), moved.clone()];
    let failure = refused(&world);
    assert_eq!(
        failure.error,
        UpdateError::TagMoved {
            kind: HomebrewKind::Formula,
            tag: world.tag.clone(),
            first: COMMIT.to_owned(),
            second: moved,
        }
    );
    let msg = failure.error.to_string();
    assert!(
        msg.contains("while the formula was rendered") && !msg.contains("cask"),
        "{msg}"
    );
}

#[test]
fn a_digest_that_differs_from_sha256sums_or_a_row_that_is_missing_stops_before_any_attestation() {
    let mut world = World::taskrock();
    let target = world.id_of(ReleaseTarget::MacosX64);
    let name = world.name_of(ReleaseTarget::MacosX64);
    let honest = world.bodies[&target].clone();
    world
        .bodies
        .insert(target, [honest.as_slice(), b"x"].concat());
    let failure = refused(&world);
    assert!(
        matches!(&failure.error, UpdateError::DigestMismatch { archive, .. } if *archive == name)
    );
    none(failure.verifier.names());
    let mut world = World::taskrock();
    let sums = String::from_utf8_lossy(&world.bodies[&SUMS_ID]).into_owned();
    let without = sums
        .lines()
        .filter(|line| !line.ends_with(&name))
        .collect::<Vec<_>>()
        .join(
            "
",
        )
        + "
";
    world.bodies.insert(SUMS_ID, without.into_bytes());
    let failure = refused(&world);
    assert_eq!(failure.error, UpdateError::MissingSumsRow { archive: name });
    assert_eq!(failure.source.asset_requests().len(), 1);
    none(failure.verifier.names());
}

#[test]
fn malformed_and_duplicate_sums_rows_are_refused_while_unrelated_valid_rows_are_not() {
    let valid = format!("{}  unrelated.txt\n", "e".repeat(64));
    for (case, text) in [
        ("garbage", "not a sums file\n".to_owned()),
        ("no final newline", valid.trim_end().to_owned()),
        ("duplicate row", format!("{valid}{valid}")),
        (
            "upper-case digest",
            format!("{}  a.tar.gz\n", "E".repeat(64)),
        ),
        ("empty", String::new()),
    ] {
        let mut world = World::taskrock();
        world.bodies.insert(SUMS_ID, text.into_bytes());
        let failure = refused(&world);
        assert!(
            matches!(failure.error, UpdateError::InvalidSums(_)),
            "{case}"
        );
        assert!(failure.verifier.names().is_empty(), "{case}");
    }
}

#[test]
fn two_release_assets_of_one_name_are_refused_before_a_tag_or_an_asset_is_requested() {
    let mut world = World::taskrock();
    let again = world.release.assets[1].clone();
    world.release.assets.push(again.clone());
    let failure = refused(&world);
    assert_eq!(
        failure.error,
        UpdateError::DuplicateReleaseAsset { asset: again.name }
    );
    without_calls(&failure);
}

#[test]
fn a_binary_that_does_not_match_the_target_or_the_archive_that_hides_it_refuses_the_release() {
    let table: [(&str, ReleaseTarget, Vec<u8>, Expect); 3] = [
        (
            "an x86_64 binary in the arm64 archive",
            ReleaseTarget::MacosArm64,
            archive_of(
                "taskrock",
                &std::fs::read(super::world::data("macho/hello-x86_64-apple-darwin"))
                    .unwrap_or_default(),
                0o755,
            ),
            |error| {
                matches!(
                    error,
                    UpdateError::Macho {
                        failure: MachoError::Architecture { .. },
                        ..
                    }
                )
            },
        ),
        (
            "a macOS binary without the executable bit",
            ReleaseTarget::MacosArm64,
            archive_of(
                "taskrock",
                &std::fs::read(super::world::data("macho/hello-aarch64-apple-darwin"))
                    .unwrap_or_default(),
                0o644,
            ),
            |error| {
                matches!(
                    error,
                    UpdateError::Archive {
                        failure: ArchiveError::NotExecutable,
                        ..
                    }
                )
            },
        ),
        (
            "a Linux archive without the binary",
            ReleaseTarget::LinuxX64,
            archive_of("other", b"x", 0o755),
            |error| {
                matches!(
                    error,
                    UpdateError::Archive {
                        failure: ArchiveError::MissingBinary,
                        ..
                    }
                )
            },
        ),
    ];
    for (case, target, bytes, expect) in table {
        let mut world = World::taskrock();
        world.bodies.insert(world.id_of(target), bytes);
        world.publish();
        let failure = refused(&world);
        assert!(expect(&failure.error), "{case}: {:?}", failure.error);
        assert_eq!(failure.verifier.names().len(), 4, "{case}");
    }
}

#[test]
fn a_release_never_moves_a_formula_backwards_or_changes_it_in_place() {
    let world = World::taskrock();
    let text = world.updated_text();
    let version = |text: &str| {
        FormulaVersion::Stable(Version::parse(text).unwrap_or_else(|| unreachable!("{text}")))
    };
    let newer = text.replace("v0.4.1", "v0.5.0");
    let existing =
        Existing::classify(&newer, &world.formula).unwrap_or_else(|e| unreachable!("{e}"));
    let failure = fail(&world, world.source(), FakeVerifier::default(), &existing);
    assert_eq!(
        failure.error,
        UpdateError::Homebrew(HomebrewError::Downgrade {
            kind: HomebrewKind::Formula,
            formula: "taskrock".to_owned(),
            existing: Box::new(version("0.5.0")),
            requested: Box::new(version("0.4.1")),
        })
    );
    let down_msg = failure.error.to_string();
    assert!(
        down_msg.contains("formula ") && !down_msg.contains("cask "),
        "{down_msg}"
    );
    let edited = format!("{text}# hand edit\n");
    let existing =
        Existing::classify(&edited, &world.formula).unwrap_or_else(|e| unreachable!("{e}"));
    let failure = fail(&world, world.source(), FakeVerifier::default(), &existing);
    assert_eq!(
        failure.error,
        UpdateError::Homebrew(HomebrewError::SameVersionChanged {
            kind: HomebrewKind::Formula,
            formula: "taskrock".to_owned(),
            version: version("0.4.1"),
        })
    );
    let same_msg = failure.error.to_string();
    assert!(
        same_msg.contains("formula ") && !same_msg.contains("cask "),
        "{same_msg}"
    );
}

#[test]
fn asset_names_that_homebrew_would_misread_or_that_collide_are_refused_before_any_request() {
    let identity = "name = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\n";
    let dated = config(
        identity,
        "linux-x64 = \"widget-x86_64.tar.gz\"\nmacos-arm64 = \"widget-2026-11-{{ version }}.tar.gz\"\n",
    );
    let collide = config(
        identity,
        "linux-x64 = \"widget-{{ version }}.tar.gz\"\nmacos-arm64 = \"widget-1.2.3.tar.gz\"\n",
    );
    let cases = [("date", dated, "28.1.0"), ("collision", collide, "1.2.3")];
    for (case, formula, version) in cases {
        let tag = format!("v{version}");
        let world = World::new(formula, &tag, version);
        let failure = refused(&world);
        match case {
            "date" => assert!(matches!(
                failure.error,
                UpdateError::DateVersionAsset {
                    kind: HomebrewKind::Formula,
                    ..
                }
            )),
            _ => assert!(matches!(
                failure.error,
                UpdateError::DuplicateExpandedAsset {
                    kind: HomebrewKind::Formula,
                    ..
                }
            )),
        }
        let msg = failure.error.to_string();
        assert!(msg.contains("formula ") && !msg.contains("cask "), "{msg}");
        without_calls(&failure);
    }
}

#[test]
fn metadata_that_cannot_be_read_at_the_tag_refuses_the_release() {
    let mut world = World::taskrock();
    world.files.remove("crates/taskrock/Cargo.toml");
    assert_eq!(
        refused(&world).error,
        UpdateError::ManifestMissing {
            manifest: "crates/taskrock/Cargo.toml".to_owned()
        }
    );
    let mut world = World::taskrock();
    world.files.insert(
        "Cargo.toml".to_owned(),
        "[workspace]\nmembers = []\n".to_owned(),
    );
    assert!(matches!(
        refused(&world).error,
        UpdateError::Homebrew(HomebrewError::MissingMetadata { .. })
    ));
}
