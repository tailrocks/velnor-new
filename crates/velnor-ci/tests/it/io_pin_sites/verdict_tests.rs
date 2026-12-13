// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeSet;

use super::allow::{Entry, Required, Unscanned, exact};
use super::verdict::{Content, Expected, Rules, verdict};

pub(super) const MISE: &str = "[tools]\nrust = \"9.1.0\"\nmr-boxington = \"9.2.0\"\n";
const SAMPLE: &str = "generator/samples/alpha/view/mise.toml";
pub(super) const FORMS: &[&str] = &["mise.toml tool"];
pub(super) const REQUIRED: &[Required] = &[Required {
    path: "mise.toml",
    forms: &["mise.toml tool"],
}];

pub(super) fn expected() -> Expected {
    Expected {
        rust: "9.1.0".to_owned(),
        mbx: "9.2.0".to_owned(),
        owned_rust: "8.1.0".to_owned(),
        owned_mbx: "8.2.0".to_owned(),
        exempt_mbx: "7.2.0".to_owned(),
        exempt_samples: BTreeSet::new(),
        samples: BTreeSet::from(["alpha".to_owned()]),
    }
}

pub(super) fn tree(extra: Vec<(&str, Content)>) -> Vec<(String, Content)> {
    let mut files = vec![
        ("mise.toml".to_owned(), Content::Text(MISE.to_owned())),
        (SAMPLE.to_owned(), Content::Text(MISE.to_owned())),
    ];
    files.extend(
        extra
            .into_iter()
            .map(|(path, content)| (path.to_owned(), content)),
    );
    files
}

pub(super) fn judged(
    files: &[(String, Content)],
    entries: &[Entry],
    unscanned: &[Unscanned],
    required: &[Required],
    forms: &[&'static str],
) -> Vec<String> {
    let rules = Rules {
        entries,
        unscanned,
        required,
        forms,
        samples_without_mise: &[],
    };
    verdict(&expected(), &rules, files)
}

pub(super) fn plain(files: &[(String, Content)]) -> Vec<String> {
    judged(files, &[], &[], REQUIRED, FORMS)
}

pub(super) fn mentions(problems: &[String], needles: &[&str]) -> bool {
    problems
        .iter()
        .any(|problem| needles.iter().all(|needle| problem.contains(needle)))
}

pub(super) fn text(body: &str) -> Content {
    Content::Text(body.to_owned())
}

#[test]
fn a_tree_that_pins_the_policy_everywhere_has_no_problem() {
    let problems = plain(&tree(Vec::new()));
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn a_mutated_toolchain_pin_is_a_problem() {
    let wrong = MISE.replace("9.1.0", "9.0.9");
    let floating = format!("env:\n  RUSTUP_TOOLCHAIN: {}\n", "stable");
    let files = tree(vec![
        ("other/mise.toml", text(&wrong)),
        (".github/workflows/x.yml", text(&floating)),
    ]);
    let problems = plain(&files);
    assert!(
        mentions(&problems, &["other/mise.toml", "pins 9.0.9"]),
        "{problems:?}"
    );
    assert!(
        mentions(&problems, &["x.yml", "pins stable"]),
        "{problems:?}"
    );
}

#[test]
fn a_file_that_cannot_be_read_as_text_is_a_problem_unless_listed() {
    for content in [Content::NotUtf8, Content::NotRegular] {
        let files = tree(vec![("blob.bin", content)]);
        let problems = plain(&files);
        assert!(
            mentions(&problems, &["blob.bin", "not listed in UNSCANNED"]),
            "{problems:?}"
        );
    }
    let listed = [Unscanned {
        path: "blob.bin",
        reason: "a binary fixture",
    }];
    let files = tree(vec![("blob.bin", Content::NotUtf8)]);
    let problems = judged(&files, &[], &listed, REQUIRED, FORMS);
    assert!(problems.is_empty(), "{problems:?}");
}

#[test]
fn an_unreadable_file_is_a_problem() {
    let files = tree(vec![("a.txt", Content::Unreadable("denied".to_owned()))]);
    assert!(mentions(&plain(&files), &["a.txt", "denied"]));
}

#[test]
fn a_missing_required_file_or_form_is_a_problem() {
    let required = [
        Required {
            path: "mise.toml",
            forms: &["mise.lock version"],
        },
        Required {
            path: "rust-toolchain.toml",
            forms: &["rust-toolchain channel"],
        },
    ];
    let problems = judged(&tree(Vec::new()), &[], &[], &required, FORMS);
    assert!(
        mentions(&problems, &["mise.toml", "mise.lock version"]),
        "{problems:?}"
    );
    assert!(
        mentions(
            &problems,
            &["rust-toolchain.toml", "is required and is not tracked"]
        ),
        "{problems:?}"
    );
}

#[test]
fn a_pin_form_that_no_file_holds_is_a_problem() {
    let problems = judged(&tree(Vec::new()), &[], &[], REQUIRED, &["rustup default"]);
    assert!(mentions(&problems, &["rustup default"]), "{problems:?}");
}

#[test]
fn an_allowlist_entry_must_allow_exactly_the_stale_pins_it_declares() {
    let stale = text("[tools]\nrust = \"1.0.0\"\n");
    let files = tree(vec![("old/mise.toml", stale)]);
    let matching = [exact("old/", None, &["1.0.0"], 1, "a frozen fixture")];
    assert_eq!(
        judged(&files, &matching, &[], REQUIRED, FORMS),
        Vec::<String>::new()
    );
    let fewer = [exact("old/", None, &["1.0.0"], 0, "a frozen fixture")];
    let problems = judged(&files, &fewer, &[], REQUIRED, FORMS);
    assert!(
        mentions(&problems, &["old/", "allows 0 stale pins but 1 were found"]),
        "{problems:?}"
    );
    let more = [exact("old/", None, &["1.0.0"], 2, "a frozen fixture")];
    let problems = judged(&files, &more, &[], REQUIRED, FORMS);
    assert!(
        mentions(&problems, &["allows 2 stale pins but 1 were found"]),
        "{problems:?}"
    );
    let unused = [exact("nowhere/", None, &["1.0.0"], 1, "a frozen fixture")];
    let problems = judged(&tree(Vec::new()), &unused, &[], REQUIRED, FORMS);
    assert!(
        mentions(&problems, &["nowhere/", "but 0 were found"]),
        "{problems:?}"
    );
}

#[test]
fn an_unused_unscanned_entry_is_a_problem() {
    let listed = [Unscanned {
        path: "gone/",
        reason: "a binary fixture",
    }];
    let problems = judged(&tree(Vec::new()), &[], &listed, REQUIRED, FORMS);
    assert!(
        mentions(&problems, &["gone/", "holds no unscanned file"]),
        "{problems:?}"
    );
}

#[test]
fn a_sample_without_a_mise_toml_is_a_problem() {
    let mut expected = expected();
    expected.samples.insert("beta".to_owned());
    let rules = Rules {
        entries: &[],
        unscanned: &[],
        required: REQUIRED,
        forms: FORMS,
        samples_without_mise: &[],
    };
    let problems = verdict(&expected, &rules, &tree(Vec::new()));
    assert!(mentions(&problems, &["beta"]), "{problems:?}");
}

#[test]
fn an_empty_tree_is_a_problem() {
    let rules = Rules {
        entries: &[],
        unscanned: &[],
        required: &[],
        forms: &[],
        samples_without_mise: &["alpha"],
    };
    let problems = verdict(&expected(), &rules, &[]);
    assert!(mentions(&problems, &["no file is tracked"]), "{problems:?}");
}

#[test]
fn a_sample_whose_mise_toml_pins_neither_tool_is_a_problem() {
    let files = [
        ("mise.toml".to_owned(), text(MISE)),
        (SAMPLE.to_owned(), text("[tools]\n")),
    ];
    let problems = plain(&files);
    for tool in ["rust", "mr-boxington"] {
        assert!(
            mentions(&problems, &["sample alpha", &format!("pins no {tool}")]),
            "{problems:?}"
        );
    }
}

#[test]
fn a_file_that_is_not_valid_toml_is_a_problem() {
    let files = tree(vec![("other/mise.toml", text("[tools\n"))]);
    let problems = plain(&files);
    assert!(
        mentions(&problems, &["other/mise.toml", "not valid TOML"]),
        "{problems:?}"
    );
}

#[test]
fn an_allowlist_entry_without_a_reason_is_a_problem() {
    let files = tree(vec![("old/mise.toml", text("[tools]\nrust = \"1.0.0\"\n"))]);
    let entries = [exact("old/", None, &["1.0.0"], 1, "")];
    let problems = judged(&files, &entries, &[], REQUIRED, FORMS);
    assert!(
        mentions(&problems, &["old/", "has no reason"]),
        "{problems:?}"
    );
}

#[test]
fn an_unscanned_entry_without_a_reason_is_a_problem() {
    let listed = [Unscanned {
        path: "blob.bin",
        reason: "",
    }];
    let files = tree(vec![("blob.bin", Content::NotUtf8)]);
    let problems = judged(&files, &[], &listed, REQUIRED, FORMS);
    assert!(
        mentions(&problems, &["blob.bin", "has no reason"]),
        "{problems:?}"
    );
}

#[test]
fn a_tree_without_a_generator_sample_is_a_problem() {
    let mut expected = expected();
    expected.samples.clear();
    let rules = Rules {
        entries: &[],
        unscanned: &[],
        required: REQUIRED,
        forms: FORMS,
        samples_without_mise: &[],
    };
    let problems = verdict(&expected, &rules, &tree(Vec::new()));
    assert!(
        mentions(&problems, &["no generator sample"]),
        "{problems:?}"
    );
}

#[test]
fn a_v_prefixed_rust_pin_is_a_problem_and_a_v_prefixed_mbx_pin_is_not() {
    let rust = MISE.replace("\"9.1.0\"", "\"v9.1.0\"");
    let mbx = MISE.replace("\"9.2.0\"", "\"v9.2.0\"");
    let files = tree(vec![
        ("rust/mise.toml", text(&rust)),
        ("mbx/mise.toml", text(&mbx)),
    ]);
    let problems = plain(&files);
    assert!(
        mentions(&problems, &["rust/mise.toml", "pins v9.1.0"]),
        "{problems:?}"
    );
    assert!(
        !problems.iter().any(|problem| problem.contains("mbx/")),
        "{problems:?}"
    );
}
