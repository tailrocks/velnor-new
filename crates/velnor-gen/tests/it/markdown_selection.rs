// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use velnor_model::{InputKey, InputOwner, RustSelection, SelectionReason};

use crate::select::{assert_selects, changed, name, path, some, two_roots, unknown};

#[test]
fn markdown_only_change_selects_nothing() {
    let none = || vec![RustSelection::None, RustSelection::None];
    let nothing: Vec<(&[&str], Vec<RustSelection>)> = vec![
        (&["AGENTS.md"], none()),
        (&["CLAUDE.md"], none()),
        (&["renovate.json"], none()),
        (&[".github/AGENTS.md"], none()),
        (&["generator/CONFIG.md"], none()),
        (&["ci-helper/docs/report.md"], none()),
        (&["images/runner/README.MD"], none()),
        (&["site/content/guide.mdx"], none()),
        (
            &["generator/CONFIG.md", "site/guide.mdx", "renovate.json"],
            none(),
        ),
    ];
    assert_selects(&two_roots(), nothing);
}

#[test]
fn a_look_alike_of_a_prose_file_still_selects_everything() {
    let facts = two_roots();
    for file in [
        "data/renovate.json",
        "renovate.json5",
        "site/guide.markdown",
        "site/guide.md.bak",
        "site/guide.mdx.tmpl",
    ] {
        assert_selects(&facts, vec![(&[file], vec![unknown(file), unknown(file)])]);
    }
    let mut off = two_roots();
    off.config.default_ignores = false;
    assert_selects(
        &off,
        vec![(
            &["site/guide.mdx"],
            vec![unknown("site/guide.mdx"), unknown("site/guide.mdx")],
        )],
    );
}

#[test]
fn a_prose_file_inside_a_package_or_a_nested_root_keeps_selecting_it() {
    assert_selects(
        &two_roots(),
        vec![
            (
                &["app/guide.mdx"],
                vec![
                    some(&[("app", changed("app/guide.mdx"))]),
                    RustSelection::None,
                ],
            ),
            (
                &["helper/guide.mdx"],
                vec![unknown("helper/guide.mdx"), unknown("helper/guide.mdx")],
            ),
        ],
    );
}

#[test]
fn included_markdown_selects_its_crate() {
    let mut facts = two_roots();
    for file in ["site/guide.md", "site/guide.mdx"] {
        facts.compile_inputs.insert(
            InputKey::Path(path(file)),
            BTreeSet::from([InputOwner::named(name("app"))]),
        );
    }
    let reason = |file: &str| SelectionReason::Input(path(file));
    assert_selects(
        &facts,
        vec![
            (
                &["site/guide.md"],
                vec![
                    some(&[("app", reason("site/guide.md"))]),
                    RustSelection::None,
                ],
            ),
            (
                &["site/guide.mdx"],
                vec![
                    some(&[("app", reason("site/guide.mdx"))]),
                    RustSelection::None,
                ],
            ),
            (
                &["site/other.md"],
                vec![RustSelection::None, RustSelection::None],
            ),
        ],
    );
}
