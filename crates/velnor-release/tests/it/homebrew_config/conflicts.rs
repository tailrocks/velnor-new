// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{ContentProblem, FormulaName, HomebrewError, PlatformProblem, parse_config};

use super::HEADER;
use crate::fixture::TestResult;

const PLATFORMS: &str =
    "\n[formula.platforms]\nlinux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\n";

fn stable_block(name: &str, extra: &str) -> String {
    format!(
        "[[formula]]\nname = \"{name}\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\n{extra}{PLATFORMS}"
    )
}

fn preview_block(name: &str, extra: &str) -> String {
    format!(
        "[[formula]]\nname = \"{name}\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{{{ commit }}}}\"\nchannel = \"preview\"\n{extra}{PLATFORMS}"
    )
}

#[test]
fn reciprocal_pairs_chains_and_file_order_are_accepted() -> TestResult {
    let doc = format!(
        "{HEADER}\n{}\n{}\n{}",
        stable_block("c-tool", "conflicts_with = [\"b-tool\"]\n"),
        stable_block("a-tool", "conflicts_with = [\"b-tool\"]\n"),
        preview_block("b-tool", "conflicts_with = [\"c-tool\", \"a-tool\"]\n"),
    );
    let config = parse_config(&doc)?;
    let peers: Vec<&str> = config.formulas[2]
        .conflicts_with
        .iter()
        .map(FormulaName::as_str)
        .collect();
    assert_eq!(peers, ["c-tool", "a-tool"]);

    let component: Vec<&str> = config
        .conflict_component(&config.formulas[1].name)
        .into_iter()
        .map(|formula| formula.name.as_str())
        .collect();
    assert_eq!(component, ["c-tool", "b-tool"]);
    Ok(())
}

#[test]
fn three_way_mutual_conflicts_are_accepted() -> TestResult {
    let doc = format!(
        "{HEADER}\n{}\n{}\n{}",
        stable_block("alpha", "conflicts_with = [\"beta\", \"gamma\"]\n"),
        stable_block("beta", "conflicts_with = [\"alpha\", \"gamma\"]\n"),
        stable_block("gamma", "conflicts_with = [\"alpha\", \"beta\"]\n"),
    );
    let config = parse_config(&doc)?;
    let component: Vec<&str> = config
        .conflict_component(&config.formulas[0].name)
        .into_iter()
        .map(|formula| formula.name.as_str())
        .collect();
    assert_eq!(component, ["beta", "gamma"]);
    Ok(())
}

#[test]
fn invalid_conflict_peer_name_fails_with_invalid_formula_name() {
    let doc = format!(
        "{HEADER}\n{}",
        stable_block("widget", "conflicts_with = [\"BadName\"]\n")
    );
    let err = parse_config(&doc)
        .err()
        .unwrap_or_else(|| unreachable!("expected invalid peer name error"));
    assert_eq!(
        err,
        HomebrewError::InvalidFormulaName {
            name: "BadName".to_owned()
        }
    );
    assert!(err.to_string().starts_with(".velnor/homebrew.toml: "));
}

#[test]
fn self_duplicate_unknown_and_one_way_conflicts_are_refused() {
    let cases = [
        (
            "self-conflict",
            format!(
                "{HEADER}\n{}",
                stable_block("widget", "conflicts_with = [\"widget\"]\n")
            ),
            HomebrewError::Content {
                formula: "widget".to_owned(),
                problem: ContentProblem::SelfConflict,
            },
            ".velnor/homebrew.toml: formula widget conflicts with itself",
        ),
        (
            "duplicate peer",
            format!(
                "{HEADER}\n{}\n{}",
                stable_block(
                    "widget",
                    "conflicts_with = [\"widget-preview\", \"widget-preview\"]\n"
                ),
                preview_block("widget-preview", "conflicts_with = [\"widget\"]\n"),
            ),
            HomebrewError::Content {
                formula: "widget".to_owned(),
                problem: ContentProblem::DuplicateConflict {
                    other: "widget-preview".to_owned(),
                },
            },
            ".velnor/homebrew.toml: formula widget lists \"widget-preview\" in conflicts_with twice",
        ),
        (
            "unknown peer",
            format!(
                "{HEADER}\n{}",
                stable_block("widget", "conflicts_with = [\"missing\"]\n")
            ),
            HomebrewError::Content {
                formula: "widget".to_owned(),
                problem: ContentProblem::UnknownConflict {
                    other: "missing".to_owned(),
                },
            },
            ".velnor/homebrew.toml: formula widget conflicts with \"missing\", which is not another [[formula]] of this file",
        ),
        (
            "missing reverse link",
            format!(
                "{HEADER}\n{}\n{}",
                stable_block("widget", "conflicts_with = [\"widget-preview\"]\n"),
                preview_block("widget-preview", ""),
            ),
            HomebrewError::Content {
                formula: "widget-preview".to_owned(),
                problem: ContentProblem::MissingConflict {
                    missing: "widget".to_owned(),
                },
            },
            ".velnor/homebrew.toml: formula widget-preview must list \"widget\" in conflicts_with",
        ),
        (
            "three-way missing back-edge",
            format!(
                "{HEADER}\n{}\n{}\n{}",
                stable_block("alpha", "conflicts_with = [\"beta\"]\n"),
                stable_block("beta", "conflicts_with = [\"alpha\", \"gamma\"]\n"),
                preview_block("gamma", ""),
            ),
            HomebrewError::Content {
                formula: "gamma".to_owned(),
                problem: ContentProblem::MissingConflict {
                    missing: "beta".to_owned(),
                },
            },
            ".velnor/homebrew.toml: formula gamma must list \"beta\" in conflicts_with",
        ),
    ];

    for (label, doc, expected, message) in cases {
        let err = parse_config(&doc)
            .err()
            .unwrap_or_else(|| unreachable!("expected conflict error for {label}"));
        assert_eq!(err, expected, "{label}");
        assert_eq!(err.to_string(), message, "{label}");
    }
}

#[test]
fn preview_channel_refuses_version_placeholder_in_asset_templates() {
    let doc = format!(
        "{HEADER}\n[[formula]]\nname = \"widget-preview\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{{{ commit }}}}\"\nchannel = \"preview\"\n\n[formula.platforms]\nlinux-x64 = \"widget-{{{{ version }}}}-x86_64-unknown-linux-musl.tar.gz\"\nmacos-arm64 = \"widget-aarch64-apple-darwin.tar.gz\"\n"
    );
    let err = parse_config(&doc)
        .err()
        .unwrap_or_else(|| unreachable!("expected preview asset error"));
    assert_eq!(
        err,
        HomebrewError::Platform {
            formula: "widget-preview".to_owned(),
            problem: PlatformProblem::PreviewVersionAsset {
                platform: "linux-x64".to_owned(),
                asset: "widget-{{ version }}-x86_64-unknown-linux-musl.tar.gz".to_owned(),
            },
        }
    );
    assert_eq!(
        err.to_string(),
        ".velnor/homebrew.toml: formula widget-preview has asset \"widget-{{ version }}-x86_64-unknown-linux-musl.tar.gz\" for linux-x64, which cannot hold {{ version }} on the preview channel"
    );

    let macos_doc = format!(
        "{HEADER}\n[[formula]]\nname = \"widget-preview\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{{{ commit }}}}\"\nchannel = \"preview\"\n\n[formula.platforms]\nlinux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\nmacos-arm64 = \"widget-{{{{ version }}}}-aarch64-apple-darwin.tar.gz\"\n"
    );
    assert_eq!(
        parse_config(&macos_doc)
            .err()
            .unwrap_or_else(|| unreachable!("expected macos preview asset error")),
        HomebrewError::Platform {
            formula: "widget-preview".to_owned(),
            problem: PlatformProblem::PreviewVersionAsset {
                platform: "macos-arm64".to_owned(),
                asset: "widget-{{ version }}-aarch64-apple-darwin.tar.gz".to_owned(),
            },
        }
    );
}
