// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_ci::homebrew::UpdateError;
use velnor_ci::homebrew_verify::{
    Change, ChangeKind, Classification, HomebrewVerifyError, Tree, Verified, admit,
    check_case_collisions, check_layout, check_proposal, classify, detect_rows, linux_packages,
    rename_keys, same_repository_head, verify_formula,
};
use velnor_release::homebrew::Version;
use velnor_release::{FormulaName, HomebrewError, ReleaseTarget, parse_config};

use super::fixture::{VELNOR_GEN_IDENTITY, taskrock_config, two_formula_config, with_packages};
use crate::homebrew_update::fakes::FakeVerifier;
use crate::homebrew_update::world::{COMMIT, TASKROCK_IDENTITY, World, sha256_hex};

type Expect = fn(&HomebrewVerifyError) -> bool;
type Case<'a> = (&'a str, &'a str, &'a str, Expect);

fn change(kind: ChangeKind, path: &str) -> Change {
    Change {
        kind,
        path: path.to_owned(),
    }
}

fn name(text: &str) -> FormulaName {
    FormulaName::parse(text).unwrap_or_else(|e| unreachable!("{e}"))
}

fn tree(entries: &[(&str, &str)]) -> Tree {
    let mut bytes = Vec::new();
    for (mode, path) in entries {
        bytes.extend_from_slice(format!("{mode} blob {}\t{path}\0", "a".repeat(40)).as_bytes());
    }
    Tree::parse(&bytes).unwrap_or_else(|e| unreachable!("{e}"))
}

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
                HomebrewVerifyError::Update {
                    error: UpdateError::Homebrew(HomebrewError::Downgrade { .. }),
                    ..
                }
            )
        }),
        (
            "same version over an edited base",
            &edited,
            &newer,
            |error| {
                matches!(
                    error,
                    HomebrewVerifyError::Update {
                        error: UpdateError::Homebrew(HomebrewError::SameVersionChanged { .. }),
                        ..
                    }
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
        Err(HomebrewVerifyError::Update {
            error: UpdateError::TagMoved { .. },
            ..
        })
    ));
}

#[test]
fn only_allowlisted_paths_classify_and_case_variants_are_refused() {
    let refused = [
        "Formula/sub/x.rb",
        "Formula/x.txt",
        "Formula/.rb",
        "Formula/Widget.rb",
        "Formula",
        "formula",
        "FORMULA",
        "formula/w.rb",
        "FORMULA/w.rb",
        "Aliases",
        "Aliases/widget",
        "ALIASES/widget",
        "formula_renames.json",
        "tap_migrations.json",
        "TAP_MIGRATIONS.json",
        "Formula_Renames.json",
        "HomebrewFormula",
        "HomebrewFormula/a.rb",
        "homebrewformula/a.rb",
        "widget.rb",
        "Widget.RB",
        "cmd/x.rb",
        "Casks/x.rb",
        "docs/a.rb",
        "docs/a.RB",
        "src/Aliases/x",
        "Readme.md",
        ".GitHub/workflows/ci.yml",
        ".VELNOR/homebrew.toml",
    ];
    for path in refused {
        let result = classify(&[change(ChangeKind::Added, path)]);
        assert!(result.is_err(), "{path}");
    }
    for path in [
        "README.md",
        "LICENSE",
        ".gitignore",
        "Formula/widget.rb",
        ".velnor/homebrew.toml",
        ".github/workflows/ci.yml",
        "docs/a.md",
    ] {
        let result = classify(&[change(ChangeKind::Modified, path)]);
        assert!(result.is_ok(), "{path}");
    }
    let both = classify(&[
        change(ChangeKind::Added, "Formula/widget.rb"),
        change(ChangeKind::Modified, ".github/workflows/ci.yml"),
    ])
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(both.formulas.len(), 1);
    assert_eq!(both.guarded.len(), 1);
}

fn classification(kind: ChangeKind, formula: &str, guarded: &[&str]) -> Classification {
    Classification {
        formulas: BTreeMap::from([(name(formula), kind)]),
        guarded: guarded.iter().map(|path| (*path).to_owned()).collect(),
    }
}

#[test]
fn admission_follows_the_base_config_the_gates_and_the_co_change_rule() {
    let config = parse_config(&taskrock_config()).unwrap_or_else(|e| unreachable!("{e}"));
    let gated = BTreeSet::from([name("taskrock")]);
    let nothing = BTreeSet::new();
    let admitted = |class: &Classification, gates: &BTreeSet<FormulaName>| {
        admit(class, &config, gates).map(|changed| changed.len())
    };
    assert_eq!(
        admitted(
            &classification(ChangeKind::Modified, "taskrock", &[]),
            &gated
        ),
        Ok(1)
    );
    assert_eq!(
        admitted(&classification(ChangeKind::Deleted, "other", &[]), &nothing),
        Ok(0)
    );
    let refusals = [
        (
            classification(ChangeKind::Deleted, "taskrock", &[]),
            &gated,
            "ListedFormulaDeleted",
        ),
        (
            classification(ChangeKind::Added, "other", &[]),
            &gated,
            "NotListed",
        ),
        (
            classification(ChangeKind::Modified, "taskrock", &[]),
            &nothing,
            "NotGated",
        ),
        (
            classification(ChangeKind::Modified, "taskrock", &[".velnor/homebrew.toml"]),
            &gated,
            "CoChange",
        ),
        (
            classification(ChangeKind::Added, "other", &[".github/workflows/ci.yml"]),
            &gated,
            "CoChange",
        ),
    ];
    for (class, gates, expected) in refusals {
        let result = admitted(&class, gates);
        let shown = format!("{result:?}");
        assert!(shown.contains(expected), "{expected}: {shown}");
    }
}

#[test]
fn a_layout_that_would_resolve_a_managed_name_elsewhere_is_refused() {
    let widget = name("widget");
    let none = BTreeMap::new();
    let refused: [&[(&str, &str)]; 13] = [
        &[("100644", "formula/a/widget.rb")],
        &[("100644", "HOMEBREWFORMULA/widget.rb")],
        &[("100644", "ALIASES/widget")],
        &[("100644", "Widget.rb")],
        &[("100644", "Aliases/widget")],
        &[("100644", "Formula/a/widget.rb")],
        &[("100644", "widget.rb")],
        &[("100644", "HomebrewFormula/widget.rb")],
        &[("100644", "HomebrewFormula/x/widget.rb")],
        &[("120000", "Formula/widget.rb")],
        &[("120000", "Aliases/other")],
        &[("160000", "Formula")],
        &[("120000", "formula_renames.json")],
    ];
    for entries in refused {
        let result = check_layout(&tree(entries), &[&widget], &none);
        assert!(result.is_err(), "{entries:?}");
    }
    let fine: [&[(&str, &str)]; 5] = [
        &[],
        &[("100644", "Formula/widget.rb")],
        &[
            ("100644", "Formula/a/other.rb"),
            ("100644", "Aliases/other"),
        ],
        &[("100644", "other.rb"), ("100644", "README.md")],
        &[("100644", "docs/widget.rb")],
    ];
    for entries in fine {
        let result = check_layout(&tree(entries), &[&widget], &none);
        assert_eq!(result, Ok(()), "{entries:?}");
    }
    let keys = BTreeMap::from([(
        "tap_migrations.json".to_owned(),
        BTreeSet::from(["widget".to_owned()]),
    )]);
    assert!(check_layout(&tree(&[]), &[&widget], &keys).is_err());
    assert_eq!(
        rename_keys("x.json", br#"{"widget":"acme/tap"}"#),
        Ok(BTreeSet::from(["widget".to_owned()]))
    );
    assert!(rename_keys("x.json", b"[1]").is_err());
}

#[test]
fn a_tree_with_two_entries_that_differ_only_in_case_is_refused() {
    let collisions: [&[(&str, &str)]; 4] = [
        &[("100644", "Formula/a.rb"), ("100644", "formula/a.rb")],
        &[("100644", "Formula/a.rb"), ("100644", "formula/b.rb")],
        &[("100644", "README.md"), ("100644", "readme.md")],
        &[("100644", "notes"), ("100644", "Notes/x")],
    ];
    for entries in collisions {
        let result = check_case_collisions(&tree(entries));
        assert!(
            matches!(result, Err(HomebrewVerifyError::CaseCollision { .. })),
            "{entries:?}"
        );
    }
    let fine: [&[(&str, &str)]; 3] = [
        &[],
        &[("100644", "Formula/a.rb"), ("100644", "Formula/b.rb")],
        &[
            ("100644", "docs/a.md"),
            ("100644", "docs/b/c.md"),
            ("100644", "README.md"),
        ],
    ];
    for entries in fine {
        assert_eq!(check_case_collisions(&tree(entries)), Ok(()), "{entries:?}");
    }
}

#[test]
fn a_formula_proposal_may_change_only_its_own_formula() {
    let formula_tree = tree(&[("100644", "Formula/widget.rb"), ("100644", "README.md")]);
    let only = [change(ChangeKind::Modified, "Formula/widget.rb")];
    let with_readme = [
        change(ChangeKind::Modified, "Formula/widget.rb"),
        change(ChangeKind::Modified, "README.md"),
    ];
    let other = [change(ChangeKind::Modified, "Formula/other.rb")];
    let deleted = [change(ChangeKind::Deleted, "Formula/widget.rb")];
    let proposal = "velnor/formula/widget";
    assert_eq!(check_proposal(proposal, &only, &formula_tree), Ok(()));
    assert_eq!(
        check_proposal("feature/x", &with_readme, &formula_tree),
        Ok(())
    );
    for changes in [&with_readme[..], &other[..], &deleted[..], &[][..]] {
        assert!(check_proposal(proposal, changes, &formula_tree).is_err());
    }
    assert!(check_proposal("velnor/formula/Bad Name", &only, &formula_tree).is_err());
    let linked = tree(&[("120000", "Formula/widget.rb")]);
    assert!(check_proposal(proposal, &only, &linked).is_err());
}

#[test]
fn only_a_pull_request_from_the_tap_itself_is_a_proposal_candidate() {
    let event = |repository: &str| {
        format!(
            "{{\"pull_request\":{{\"head\":{{\"ref\":\"velnor/formula/widget\",\"repo\":{{\"full_name\":\"{repository}\"}}}}}}}}"
        )
    };
    assert_eq!(
        same_repository_head(&event("Acme/homebrew-Tools"), "acme/homebrew-tools"),
        Ok(Some("velnor/formula/widget".to_owned()))
    );
    assert_eq!(
        same_repository_head(&event("fork/homebrew-tools"), "acme/homebrew-tools"),
        Ok(None)
    );
    let detached = r#"{"pull_request":{"head":{"ref":"velnor/formula/widget","repo":null}}}"#;
    assert_eq!(
        same_repository_head(detached, "acme/homebrew-tools"),
        Ok(None)
    );
    assert_eq!(same_repository_head("{}", "acme/homebrew-tools"), Ok(None));
    assert!(same_repository_head("not json", "acme/homebrew-tools").is_err());
}

#[test]
fn the_detect_record_holds_one_row_per_platform_and_a_hint_only_for_a_prefixed_tag() {
    let taskrock = World::taskrock();
    let version = Version::parse("0.4.1").unwrap_or_else(|| unreachable!("a version"));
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
    let version = Version::parse("0.1.118").unwrap_or_else(|| unreachable!("a version"));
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
    let version = Version::parse("0.4.1").unwrap_or_else(|| unreachable!("a version"));
    let all: Vec<Verified<'_>> = config
        .formulas
        .iter()
        .map(|formula| Verified {
            formula,
            text: String::new(),
            version,
        })
        .collect();
    assert_eq!(linux_packages(&all), ["libssl-dev", "zlib1g-dev", "zstd"]);
    assert_eq!(linux_packages(&all[..1]), ["libssl-dev", "zlib1g-dev"]);
    assert_eq!(linux_packages(&[]), Vec::<String>::new());
}
