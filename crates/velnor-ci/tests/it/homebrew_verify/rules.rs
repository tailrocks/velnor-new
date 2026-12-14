// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_ci::homebrew::UpdateError;
use velnor_ci::homebrew_verify::{
    HomebrewVerifyError, Verified, detect_rows, linux_packages, verify_formula,
};
use velnor_release::homebrew::{FormulaVersion, Version};
use velnor_release::{HomebrewError, ReleaseTarget, parse_config};

use super::fixture::{VELNOR_GEN_IDENTITY, two_formula_config, with_packages};
use crate::homebrew_update::fakes::FakeVerifier;
use crate::homebrew_update::world::{COMMIT, TASKROCK_IDENTITY, World, sha256_hex};

type Expect = fn(&HomebrewVerifyError) -> bool;
type Case<'a> = (&'a str, &'a str, &'a str, Expect);

fn verify(world: &World, base: Option<&str>, head: &str) -> Result<(), HomebrewVerifyError> {
    verify_formula(
        &world.formula,
        &world.tap,
        base,
        head,
        &world.source(),
        &FakeVerifier::default(),
    )
    .map(|_| ())
}

#[test]
fn a_downgrade_a_same_version_edit_and_a_rerender_of_the_base_are_refused() {
    let world = World::taskrock();
    let newer = world.expected("taskrock");
    let sha = sha256_hex(&world.bodies[&world.id_of(ReleaseTarget::LinuxX64)]);
    let edited = newer.replacen(&sha, &"f".repeat(64), 1);
    let ahead = newer.replace("v0.4.1", "v0.4.2");
    let rows: [Case<'_>; 4] = [
        ("downgrade", &ahead, &newer, |error| {
            matches!(
                error,
                HomebrewVerifyError::Update { error, .. }
                    if matches!(**error, UpdateError::Homebrew(HomebrewError::Downgrade { .. }))
            )
        }),
        (
            "same version over an edited base",
            &edited,
            &newer,
            |error| {
                matches!(
                    error,
                    HomebrewVerifyError::Update { error, .. }
                        if matches!(
                            **error,
                            UpdateError::Homebrew(HomebrewError::SameVersionChanged { .. })
                        )
                )
            },
        ),
        ("same version edit of the head", &newer, &edited, |error| {
            matches!(error, HomebrewVerifyError::NothingNew { .. })
        }),
        ("nothing new", &newer, &newer, |error| {
            matches!(error, HomebrewVerifyError::NothingNew { .. })
        }),
    ];
    for (label, base, head, expected) in rows {
        let refused = verify(&world, Some(base), head);
        assert!(
            refused.as_ref().is_err_and(expected),
            "{label}: {refused:?}"
        );
    }
}

#[test]
fn a_tag_that_moves_during_verification_is_refused() {
    let world = World::taskrock();
    let mut source = world.source();
    source.commits = vec![COMMIT.to_owned(), "f".repeat(40)];
    let refused = verify_formula(
        &world.formula,
        &world.tap,
        None,
        &world.expected("taskrock"),
        &source,
        &FakeVerifier::default(),
    );
    assert!(matches!(
        refused,
        Err(HomebrewVerifyError::Update { error, .. })
            if matches!(*error, UpdateError::TagMoved { .. })
    ));
}
#[test]
fn the_detect_record_holds_one_row_per_platform_and_a_hint_only_for_a_prefixed_tag() {
    let taskrock = World::taskrock();
    let version = FormulaVersion::Stable(
        Version::parse("0.4.1").unwrap_or_else(|| unreachable!("a version")),
    );
    let rows = detect_rows(&Verified {
        formula: &taskrock.formula,
        text: taskrock.expected("taskrock"),
        version,
    });
    assert_eq!(rows.len(), 4);
    for row in &rows {
        assert_eq!(row.formula, "taskrock");
        assert_eq!(row.expected, "0.4.1");
        assert_eq!(row.tag, None);
        assert!(
            row.url
                .starts_with("https://github.com/tailrocks/taskrock/releases/download/v0.4.1/")
        );
        assert!(row.url.ends_with(&row.asset));
    }
    let prefixed = World::velnor_gen();
    let version = FormulaVersion::Stable(
        Version::parse("0.1.118").unwrap_or_else(|| unreachable!("a version")),
    );
    let rows = detect_rows(&Verified {
        formula: &prefixed.formula,
        text: prefixed.expected("velnor-gen"),
        version,
    });
    assert_eq!(rows.len(), 4);
    assert!(rows.iter().all(|row| row.tag.as_deref() == Some("0.1.118")));
}

#[test]
fn linux_packages_are_the_sorted_union_of_the_verified_formulas() {
    let config = parse_config(&two_formula_config(
        &with_packages(TASKROCK_IDENTITY, &["zlib1g-dev", "libssl-dev"]),
        &with_packages(VELNOR_GEN_IDENTITY, &["libssl-dev", "zstd"]),
    ))
    .unwrap_or_else(|e| unreachable!("{e}"));
    let version = FormulaVersion::Stable(
        Version::parse("0.4.1").unwrap_or_else(|| unreachable!("a version")),
    );
    let all: Vec<Verified<'_>> = config
        .formulas
        .iter()
        .map(|formula| Verified {
            formula,
            text: String::new(),
            version: version.clone(),
        })
        .collect();
    assert_eq!(linux_packages(&all), ["libssl-dev", "zlib1g-dev", "zstd"]);
    assert_eq!(linux_packages(&all[..1]), ["libssl-dev", "zlib1g-dev"]);
    assert_eq!(linux_packages(&[]), Vec::<String>::new());
}
