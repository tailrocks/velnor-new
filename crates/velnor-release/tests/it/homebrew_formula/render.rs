// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::homebrew::{
    ContentProblem, MAX_FORMULA_BYTES, ReleaseFacts, render_formula, ruby_string,
};
use velnor_release::{FormulaConfig, HomebrewError, HomebrewKind, ReleaseTarget, TapRepo};

use super::{config, facts, render_taskrock, tap, taskrock, taskrock_expected, taskrock_metadata};
use crate::fixture::TestResult;

fn render(formula: &FormulaConfig, release: &ReleaseFacts) -> Result<String, HomebrewError> {
    render_formula(formula, &tap(), release, &taskrock_metadata())
}

fn with<F: FnOnce(&mut velnor_release::homebrew::CrateMetadata)>(
    change: F,
) -> Result<String, HomebrewError> {
    let mut metadata = taskrock_metadata();
    change(&mut metadata);
    render_taskrock(&metadata)
}

#[test]
fn data_strings_are_ruby_literals_that_cannot_interpolate() {
    let table: [(&str, Result<&str, HomebrewError>); 11] = [
        ("plain", Ok("\"plain\"")),
        ("#{x}", Ok("\"\\#{x}\"")),
        ("#@x", Ok("\"\\#@x\"")),
        ("#$x", Ok("\"\\#$x\"")),
        ("a # b", Ok("\"a # b\"")),
        ("trailing #", Ok("\"trailing #\"")),
        ("quote \" and \\", Ok("\"quote \\\" and \\\\\"")),
        ("## What happens", Ok("\"## What happens\"")),
        ("line\nbreak", Err(HomebrewError::ControlCharacter)),
        ("nul\0", Err(HomebrewError::ControlCharacter)),
        ("tab\t", Err(HomebrewError::ControlCharacter)),
    ];
    for (input, expected) in table {
        assert_eq!(ruby_string(input), expected.map(str::to_owned), "{input:?}");
    }
}

#[test]
fn an_interpolation_in_metadata_stays_literal_while_the_template_keeps_its_own() -> TestResult {
    let rendered = with(|metadata| {
        metadata.homepage = "https://example.test/#{evil}".to_owned();
    })?;
    assert!(rendered.contains("  homepage \"https://example.test/\\#{evil}\"\n"));
    assert!(rendered.contains("shell_output(\"#{bin}/taskrock --version\")"));
    Ok(())
}

#[test]
fn licenses_render_as_one_id_or_one_kind_of_list_and_nothing_else() {
    let refused = |license: &str| HomebrewError::UnsupportedLicense {
        license: license.to_owned(),
    };
    let table = [
        ("MIT", Ok("  license \"MIT\"\n")),
        (
            "Apache-2.0 OR MIT",
            Ok("  license any_of: [\"Apache-2.0\", \"MIT\"]\n"),
        ),
        (
            "A AND B AND C",
            Ok("  license all_of: [\"A\", \"B\", \"C\"]\n"),
        ),
        (
            "MIT OR Apache-2.0 AND BSD-3-Clause",
            Err(refused("MIT OR Apache-2.0 AND BSD-3-Clause")),
        ),
        (
            "Apache-2.0 WITH LLVM-exception",
            Err(refused("Apache-2.0 WITH LLVM-exception")),
        ),
        ("(MIT OR Apache-2.0)", Err(refused("(MIT OR Apache-2.0)"))),
        ("", Err(refused(""))),
        ("MIT OR ", Err(refused("MIT OR "))),
    ];
    for (license, expected) in table {
        let rendered = with(|metadata| metadata.license = license.to_owned());
        match expected {
            Ok(line) => assert!(
                rendered.is_ok_and(|text| text.contains(line)),
                "{license:?}"
            ),
            Err(error) => assert_eq!(rendered, Err(error), "{license:?}"),
        }
    }
}

#[test]
fn a_description_loses_one_trailing_full_stop_and_must_then_be_one_to_eighty_characters() {
    let refused = || HomebrewError::InvalidDescription {
        formula: "taskrock".to_owned(),
    };
    let long = "d".repeat(80);
    let longer = "d".repeat(81);
    let table = [
        ("Plan work.", Ok("Plan work")),
        ("Plan work", Ok("Plan work")),
        ("Two stops..", Ok("Two stops.")),
        (long.as_str(), Ok(long.as_str())),
        (longer.as_str(), Err(refused())),
        ("", Err(refused())),
        (".", Err(refused())),
    ];
    let with_stop = format!("{long}.");
    for (description, expected) in table
        .into_iter()
        .chain([(with_stop.as_str(), Ok(long.as_str()))])
    {
        let rendered = with(|metadata| metadata.description = description.to_owned());
        match expected {
            Ok(text) => assert!(
                rendered.is_ok_and(|rendered| rendered.contains(&format!("  desc \"{text}\"\n"))),
                "{description:?}"
            ),
            Err(error) => assert_eq!(rendered, Err(error), "{description:?}"),
        }
    }
}

#[test]
fn a_test_argument_outside_the_safe_set_is_refused() {
    let mut formula = taskrock();
    let release = facts(&formula, "v0.4.1", "0.4.1");
    if let Some(test) = formula.test.as_mut() {
        test.args = vec!["template".to_owned(), "$(id)".to_owned()];
    }
    assert_eq!(
        render(&formula, &release),
        Err(HomebrewError::Content {
            formula: "taskrock".to_owned(),
            problem: ContentProblem::InvalidTestArgument {
                value: "$(id)".to_owned(),
            },
        })
    );
}

#[test]
fn a_formula_without_a_test_table_asserts_only_the_version() -> TestResult {
    let mut formula = taskrock();
    formula.test = None;
    let rendered = render(&formula, &facts(&formula, "v0.4.1", "0.4.1"))?;
    assert!(rendered.contains("--version"));
    assert!(!rendered.contains("template"));
    assert!(!rendered.contains("What happens"));
    Ok(())
}

#[test]
fn dependencies_sort_ignoring_case_and_vanish_when_empty() -> TestResult {
    let mut formula = taskrock();
    let release = facts(&formula, "v0.4.1", "0.4.1");
    formula.depends_on = ["Zlib", "apr", "Gh"].map(str::to_owned).to_vec();
    let rendered = render(&formula, &release)?;
    let order: Vec<&str> = rendered
        .lines()
        .filter_map(|line| line.trim().strip_prefix("depends_on "))
        .collect();
    assert_eq!(order, ["\"apr\"", "\"Gh\"", "\"Zlib\""]);
    formula.depends_on.clear();
    assert!(!render(&formula, &release)?.contains("depends_on"));
    Ok(())
}

#[test]
fn only_the_platforms_of_the_release_get_blocks() -> TestResult {
    let formula = config(
        "name = \"taskrock\"\nsource = \"tailrocks/taskrock\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\n",
        "[formula.platforms]\nlinux-x64 = \"taskrock-x86_64-unknown-linux-musl.tar.gz\"\nmacos-arm64 = \"taskrock-aarch64-apple-darwin.tar.gz\"\n",
    );
    let rendered = render(&formula, &facts(&formula, "v0.4.1", "0.4.1"))?;
    let blocks: Vec<&str> = rendered
        .lines()
        .map(str::trim)
        .filter(|line| line.starts_with("on_"))
        .collect();
    assert_eq!(
        blocks,
        ["on_macos do", "on_arm do", "on_linux do", "on_intel do"]
    );
    assert!(rendered.contains("taskrock-aarch64-apple-darwin.tar.gz"));
    assert!(!rendered.contains("x86_64-apple-darwin"));
    Ok(())
}

#[test]
fn a_formula_is_refused_above_one_mebibyte_and_accepted_at_it() -> TestResult {
    let base = with(|metadata| metadata.homepage.clear())?.len();
    let exact = with(|metadata| metadata.homepage = "h".repeat(MAX_FORMULA_BYTES - base))?;
    assert_eq!(exact.len(), MAX_FORMULA_BYTES);
    let too_large = with(|metadata| metadata.homepage = "h".repeat(MAX_FORMULA_BYTES - base + 1))
        .err()
        .unwrap_or_else(|| unreachable!("expected FormulaTooLarge"));
    assert_eq!(
        too_large,
        HomebrewError::FormulaTooLarge {
            kind: HomebrewKind::Formula,
            formula: "taskrock".to_owned()
        }
    );
    let msg = too_large.to_string();
    assert!(msg.contains("formula ") && !msg.contains("cask "), "{msg}");
    Ok(())
}

#[test]
fn a_platform_missing_from_the_release_facts_is_left_out_not_invented() -> TestResult {
    let formula = taskrock();
    let mut release = facts(&formula, "v0.4.1", "0.4.1");
    release.archives.remove(&ReleaseTarget::MacosX64);
    let rendered = render(&formula, &release)?;
    assert_ne!(rendered, taskrock_expected());
    assert!(!rendered.contains("x86_64-apple-darwin"));
    Ok(())
}

#[test]
fn a_header_line_stays_within_the_brew_style_width_or_the_formula_is_refused() -> TestResult {
    let formula = taskrock();
    let release = facts(&formula, "v0.4.1", "0.4.1");
    let short = TapRepo::parse("tailrocks/homebrew-t").unwrap_or_else(|| unreachable!("a tap"));
    let first = render_formula(&formula, &short, &release, &taskrock_metadata())?
        .lines()
        .next()
        .map_or(0, str::len);
    let name = |extra: usize| "t".repeat(1 + extra);
    let tap = |extra: usize| {
        TapRepo::parse(&format!("tailrocks/homebrew-{}", name(extra)))
            .unwrap_or_else(|| unreachable!("a tap"))
    };
    let exact = render_formula(&formula, &tap(118 - first), &release, &taskrock_metadata())?;
    assert!(
        exact
            .lines()
            .all(|line| line.len() <= 118 || line.starts_with("  url "))
    );
    let too_long = render_formula(&formula, &tap(119 - first), &release, &taskrock_metadata())
        .err()
        .unwrap_or_else(|| unreachable!("expected HeaderTooLong"));
    assert_eq!(
        too_long,
        HomebrewError::HeaderTooLong {
            kind: HomebrewKind::Formula,
            formula: "taskrock".to_owned(),
            columns: 119,
        }
    );
    let msg = too_long.to_string();
    assert!(msg.contains("formula ") && !msg.contains("cask "), "{msg}");
    Ok(())
}

#[test]
fn the_binary_name_is_escaped_wherever_it_enters_a_ruby_string() -> TestResult {
    let mut formula = taskrock();
    formula.bin = "a\"b#{x}".to_owned();
    let rendered = render(&formula, &facts(&formula, "v0.4.1", "0.4.1"))?;
    assert!(rendered.contains("    bin.install \"a\\\"b\\#{x}\"\n"));
    assert!(rendered.contains("shell_output(\"#{bin}/a\\\"b\\#{x} --version\")"));
    assert!(rendered.contains("shell_output(\"#{bin}/a\\\"b\\#{x} template Bug\")"));
    Ok(())
}
