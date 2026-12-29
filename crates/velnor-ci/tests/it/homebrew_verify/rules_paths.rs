// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::{BTreeMap, BTreeSet};

use velnor_ci::homebrew_verify::{
    Change, ChangeKind, Classification, HomebrewVerifyError, Tree, admit, check_case_collisions,
    check_layout, check_proposal, classify, rename_keys, same_repository_head,
};
use velnor_release::{FormulaName, parse_config};

use super::fixture::taskrock_config;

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
        "Casks/sub/x.rb",
        "casks/x.rb",
        "Casks/Bad.rb",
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
        "Casks/widget.rb",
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
        casks: BTreeMap::new(),
        guarded: guarded.iter().map(|path| (*path).to_owned()).collect(),
    }
}

#[test]
fn admission_follows_the_base_config_the_gates_and_the_co_change_rule() {
    let config = parse_config(&taskrock_config()).unwrap_or_else(|e| unreachable!("{e}"));
    let gated = BTreeSet::from([name("taskrock")]);
    let nothing = BTreeSet::new();
    let admitted = |class: &Classification, gates: &BTreeSet<FormulaName>| {
        admit(class, &config, gates, &nothing)
            .map(|changed| changed.formulas.len() + changed.casks.len())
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
        let result = check_case_collisions(entries.iter().map(|(_, path)| *path));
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
        assert_eq!(
            check_case_collisions(entries.iter().map(|(_, path)| *path)),
            Ok(()),
            "{entries:?}"
        );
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
    let executable = tree(&[("100755", "Formula/widget.rb")]);
    assert_eq!(check_proposal(proposal, &only, &executable), Ok(()));
}

#[test]
fn only_a_pull_request_from_the_tap_itself_is_a_proposal_candidate() {
    let event = |repository: &str| {
        format!(
            "{{\"pull_request\":{{\"base\":{{\"sha\":\"0123456789abcdef0123456789abcdef01234567\"}},\"head\":{{\"sha\":\"89abcdef0123456789abcdef0123456789abcdef\",\"ref\":\"velnor/formula/widget\",\"repo\":{{\"full_name\":\"{repository}\"}}}}}}}}"
        )
    };
    assert_eq!(
        same_repository_head(&event("Acme/homebrew-Tools"), "acme/homebrew-tools"),
        Ok(Some(velnor_ci::homebrew_verify::PullRequestEvent {
            head_ref: Some("velnor/formula/widget".to_owned()),
            base_sha: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            head_sha: "89abcdef0123456789abcdef0123456789abcdef".to_owned(),
        }))
    );
    assert_eq!(
        same_repository_head(&event("fork/homebrew-tools"), "acme/homebrew-tools"),
        Ok(Some(velnor_ci::homebrew_verify::PullRequestEvent {
            head_ref: None,
            base_sha: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            head_sha: "89abcdef0123456789abcdef0123456789abcdef".to_owned(),
        }))
    );
    let detached = r#"{"pull_request":{"base":{"sha":"0123456789abcdef0123456789abcdef01234567"},"head":{"sha":"89abcdef0123456789abcdef0123456789abcdef","ref":"velnor/formula/widget","repo":null}}}"#;
    assert_eq!(
        same_repository_head(detached, "acme/homebrew-tools"),
        Ok(Some(velnor_ci::homebrew_verify::PullRequestEvent {
            head_ref: None,
            base_sha: "0123456789abcdef0123456789abcdef01234567".to_owned(),
            head_sha: "89abcdef0123456789abcdef0123456789abcdef".to_owned(),
        }))
    );
    assert_eq!(
        same_repository_head("{}", "acme/homebrew-tools"),
        Err(HomebrewVerifyError::Malformed(
            "GITHUB_EVENT_PATH is not a pull request event with base.sha and head.sha".to_owned()
        ))
    );
    assert!(same_repository_head("not json", "acme/homebrew-tools").is_err());
}

#[test]
fn cli_a_formula_proposal_committed_as_a_gitlink_is_refused() {
    use super::fixture::{FORMULA, Harness, Scene, base_files, gitlink, older};
    use crate::homebrew_update::world::World;

    let world = World::taskrock();
    let mut harness = Harness::new("gitlink-proposal", &[&world]);
    let scene = Scene::merged("gitlink-proposal", &base_files(Some(&older())), |repo| {
        gitlink(repo, FORMULA);
    });
    harness.write_event(&scene, "velnor/formula/taskrock", "tailrocks/homebrew-tap");
    let output = harness.verify(&scene, "taskrock");
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        super::cli_verified::text(&output),
        "velnor-ci: velnor/formula/taskrock may change only Formula/taskrock.rb\n"
    );
    harness.nothing_written();
}

#[test]
fn root_mise_pins_classify_as_guarded_and_other_mise_paths_are_refused() {
    let pins = classify(&[
        change(ChangeKind::Modified, "mise.toml"),
        change(ChangeKind::Modified, "mise.lock"),
    ])
    .unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        pins.guarded,
        BTreeSet::from(["mise.toml".to_owned(), "mise.lock".to_owned()])
    );
    assert!(pins.formulas.is_empty() && pins.casks.is_empty());
    for path in ["nested/mise.lock", ".mise.lock", "mise.toml/x", "Mise.lock"] {
        let result = classify(&[change(ChangeKind::Modified, path)]);
        assert!(
            matches!(result, Err(HomebrewVerifyError::UnexpectedChange { .. })),
            "{path}"
        );
    }
}

#[test]
fn a_mise_pin_bump_beside_a_formula_change_is_refused() {
    let config = parse_config(&taskrock_config()).unwrap_or_else(|e| unreachable!("{e}"));
    let gated = BTreeSet::from([name("taskrock")]);
    let class = classify(&[
        change(ChangeKind::Modified, "Formula/taskrock.rb"),
        change(ChangeKind::Modified, "mise.lock"),
    ])
    .unwrap_or_else(|e| unreachable!("{e}"));
    let result = admit(&class, &config, &gated, &BTreeSet::new());
    assert!(
        matches!(result, Err(HomebrewVerifyError::CoChange { .. })),
        "{result:?}"
    );
}
