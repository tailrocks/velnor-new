// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::allow::{Entry, exact, recorded};
use super::forms::{UNCLASSIFIED, text_sites};
use super::keywords::all_sites;
use super::scanner::{expect, found};
use super::verdict_tests::{FORMS, REQUIRED, judged, mentions, text, tree};

fn run(files: &[(&str, &str)], entries: &[Entry]) -> Vec<String> {
    let files = tree(
        files
            .iter()
            .map(|(path, body)| (*path, text(body)))
            .collect(),
    );
    judged(&files, entries, &[], REQUIRED, FORMS)
}

#[test]
fn a_script_without_an_extension_is_scanned() {
    let problems = run(&[("bin/build", "#!/bin/sh\ncargo +nightly build\n")], &[]);
    assert!(
        mentions(&problems, &["bin/build", "cargo toolchain", "pins nightly"]),
        "{problems:?}"
    );
}

#[test]
fn a_backslash_continuation_does_not_hide_the_toolchain() {
    let script = "\
rustup toolchain install \\
  9.1.1
rustup default \\
  9.1.2
rustup override set \\
  9.1.3
rustup toolchain install --profile minimal \\
  --component clippy \\
  9.1.4
";
    assert_eq!(
        found(text_sites("a.sh", script)),
        expect(&[
            (1, "rustup toolchain install", "9.1.1"),
            (3, "rustup default", "9.1.2"),
            (5, "rustup override", "9.1.3"),
            (7, "rustup toolchain install", "9.1.4"),
        ])
    );
}

#[test]
fn a_quoted_plus_toolchain_is_read() {
    let script = "\
cargo +\"9.1.1\" build
cargo +'9.1.2' build
cargo \"+9.1.3\" build
";
    assert_eq!(
        found(text_sites("a.sh", script)),
        expect(&[
            (1, "cargo toolchain", "9.1.1"),
            (2, "cargo toolchain", "9.1.2"),
            (3, "cargo toolchain", "9.1.3"),
        ])
    );
}

#[test]
fn a_core_prefixed_exec_pin_is_read() {
    let script = "mise exec core:rust@9.1.1 -- cargo build\n";
    assert_eq!(
        found(text_sites("a.sh", script)),
        expect(&[(1, "exec pin", "9.1.1")])
    );
}

#[test]
fn an_inline_mise_config_is_read_in_every_toml_spelling() {
    let config = "\
VELNOR_MISE_CONFIG: 'tools = { \"rust\" = [\"9.1.1\", \"9.1.2\"] }'
VELNOR_MISE_CONFIG: \"tools = { 'rust' = '9.1.3' }\"
VELNOR_MISE_CONFIG: 'tools = { rust = { version = \"9.1.4\" } }'
VELNOR_MISE_CONFIG: 'tools = { \"core:rust\" = [ \"9.1.5\" ] }'
VELNOR_MISE_CONFIG: 'tools = { rust = ${{ matrix.rust }} }'
";
    assert_eq!(
        found(text_sites("a.yml", config)),
        expect(&[
            (1, "VELNOR_MISE version", "9.1.1"),
            (1, "VELNOR_MISE version", "9.1.2"),
            (2, "VELNOR_MISE version", "9.1.3"),
            (3, "VELNOR_MISE version", "9.1.4"),
            (4, "VELNOR_MISE version", "9.1.5"),
            (5, "VELNOR_MISE version", "<unreadable>"),
        ])
    );
}

#[test]
fn an_image_tag_uses_only_the_args_before_the_first_from() {
    let dockerfile = "\
ARG V=9.1.1
FROM rust:${V} AS first
ARG V=9.1.2
FROM rust:${V} AS second
";
    assert_eq!(
        found(text_sites("Dockerfile", dockerfile)),
        expect(&[(2, "image tag", "9.1.1"), (4, "image tag", "9.1.1")])
    );
}

#[test]
fn a_toolchain_mention_no_reader_classifies_is_a_problem() {
    for (path, body) in [
        ("a.sh", "channel=\"+nightly\"\n"),
        ("ci/matrix.yml", "toolchain: nightly\n"),
        ("a.sh", "echo rust-toolchain@stable\n"),
        ("a.sh", "x=\"--toolchain\"\n"),
    ] {
        let sites = all_sites(path, body);
        assert!(
            sites.iter().any(|site| site.value == UNCLASSIFIED),
            "{path}: {sites:?}"
        );
        let problems = run(&[(path, body)], &[]);
        assert!(
            mentions(&problems, &[path, "no reader classifies"]),
            "{path}: {problems:?}"
        );
    }
}

#[test]
fn a_mention_is_allowed_by_an_exact_entry_with_a_needle_and_by_nothing_else() {
    let body = "channel=\"+nightly\"\necho ok\n";
    let anchored = [exact(
        "a.sh",
        Some("channel="),
        &[UNCLASSIFIED],
        1,
        "a fixture",
    )];
    assert_eq!(run(&[("a.sh", body)], &anchored), Vec::<String>::new());
    let elsewhere = [exact("a.sh", Some("echo"), &[UNCLASSIFIED], 1, "a fixture")];
    let problems = run(&[("a.sh", body)], &elsewhere);
    assert!(
        mentions(&problems, &["a.sh", "no reader classifies"]),
        "{problems:?}"
    );
    let unanchored = [exact("a.sh", None, &[UNCLASSIFIED], 1, "a fixture")];
    let problems = run(&[("a.sh", body)], &unanchored);
    assert!(mentions(&problems, &["without a needle"]), "{problems:?}");
}

#[test]
fn a_recorded_entry_covers_prose_but_never_an_executable_file() {
    let body = "run `cargo +nightly build` to see it\n";
    let entry = [recorded("notes/", &[UNCLASSIFIED], 1, "frozen prose")];
    assert_eq!(run(&[("notes/a.md", body)], &entry), Vec::<String>::new());
    let problems = run(&[("notes/a.sh", body)], &entry);
    assert!(
        mentions(&problems, &["notes/a.sh", "pins nightly"]),
        "{problems:?}"
    );
    let more = run(&[("notes/a.md", body), ("notes/b.md", body)], &entry);
    assert!(
        mentions(&more, &["allows 1 stale pins but 2 were found"]),
        "{more:?}"
    );
}

#[test]
fn an_indirect_pin_allows_exactly_the_variable_text_it_records() {
    let entry = [exact(
        "run.sh",
        Some("rust@"),
        &["${V}"],
        1,
        "the caller resolves V from mise.toml",
    )];
    let same = "mise --no-config exec \"rust@${V}\" -- cargo build\n";
    assert_eq!(run(&[("run.sh", same)], &entry), Vec::<String>::new());
    for swapped in ["nightly", "9.1.1", "$V", "${W}", "$(echo nightly)"] {
        let body = format!("mise --no-config exec \"rust@{swapped}\" -- cargo build\n");
        let problems = run(&[("run.sh", body.as_str())], &entry);
        assert!(
            mentions(
                &problems,
                &["run.sh", "exec pin", &format!("pins {swapped}")]
            ),
            "{swapped}: {problems:?}"
        );
    }
}
