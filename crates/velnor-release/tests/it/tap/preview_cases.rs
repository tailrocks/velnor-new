// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{ReleaseError, ReleasePlan, TapError};

use super::helpers::{HEADER, binaries, names, tap_files};
use crate::fixture::{TestResult, refusal};

fn config(packages: &[&str], extra_tap: &str, preview: bool) -> String {
    let preview_block = if preview { "[preview]\n" } else { "" };
    format!(
        "{HEADER}{}{preview_block}[tap]\nrepo = \"acme/homebrew-tools\"\n{extra_tap}",
        binaries(packages)
    )
}

pub(super) fn check_preview_formulas_suffix_and_order() -> TestResult {
    let single = ReleasePlan::read(&tap_files(&["widget"], &config(&["widget"], "", true)))?;
    assert_eq!(
        single.preview.as_ref().map(|p| &p.tap_formulas),
        Some(&names(&["widget-preview"])?)
    );

    let ordered = ReleasePlan::read(&tap_files(
        &["alpha", "beta", "gamma"],
        &config(&["alpha", "beta", "gamma"], "", true),
    ))?;
    assert_eq!(
        ordered.preview.as_ref().map(|p| &p.tap_formulas),
        Some(&names(&["alpha-preview", "beta-preview", "gamma-preview"])?)
    );

    let subset = ReleasePlan::read(&tap_files(
        &["alpha", "beta", "gamma"],
        &config(
            &["alpha", "beta", "gamma"],
            "formulas = [\"gamma\", \"alpha\"]\n",
            true,
        ),
    ))?;
    assert_eq!(
        subset.preview.as_ref().map(|p| &p.tap_formulas),
        Some(&names(&["gamma-preview", "alpha-preview"])?)
    );

    let tap_alone = ReleasePlan::read(&tap_files(&["widget"], &config(&["widget"], "", false)))?;
    assert_eq!(tap_alone.preview, None);
    assert_eq!(
        tap_alone.tap.as_ref().map(|t| &t.formulas),
        Some(&names(&["widget"])?)
    );

    let preview_alone = ReleasePlan::read(&tap_files(
        &["widget"],
        &format!("{HEADER}{}[preview]\nkeep = 5\n", binaries(&["widget"])),
    ))?;
    assert_eq!(
        preview_alone.preview.as_ref().map(|p| &p.tap_formulas),
        Some(&Vec::new())
    );
    assert_eq!(preview_alone.tap, None);
    Ok(())
}

pub(super) fn check_preview_formula_collision() -> TestResult {
    let expected = TapError::PreviewFormulaCollision {
        formula: "widget".to_owned(),
        preview: "widget-preview".to_owned(),
    };
    assert_eq!(
        expected.to_string(),
        ".velnor/release.toml: [tap] preview formula \"widget-preview\" derived from \"widget\" collides with a stable tap formula"
    );

    for extra_tap in ["", "formulas = [\"widget-preview\", \"widget\"]\n"] {
        let error = refusal(&tap_files(
            &["widget", "widget-preview"],
            &config(&["widget", "widget-preview"], extra_tap, true),
        ));
        assert_eq!(
            error,
            Some(ReleaseError::Tap(expected.clone())),
            "{extra_tap}"
        );
    }

    let subset = ReleasePlan::read(&tap_files(
        &["widget", "widget-preview"],
        &config(
            &["widget", "widget-preview"],
            "formulas = [\"widget\"]\n",
            true,
        ),
    ))?;
    assert_eq!(
        subset.preview.as_ref().map(|p| &p.tap_formulas),
        Some(&names(&["widget-preview"])?)
    );

    let without_preview = ReleasePlan::read(&tap_files(
        &["widget", "widget-preview"],
        &config(&["widget", "widget-preview"], "", false),
    ))?;
    assert_eq!(without_preview.preview, None);
    assert_eq!(
        without_preview.tap.as_ref().map(|t| &t.formulas),
        Some(&names(&["widget", "widget-preview"])?)
    );
    Ok(())
}

pub(super) fn check_preview_name_length_boundary() -> TestResult {
    let name56 = "a".repeat(56);
    let preview56 = format!("{name56}-preview");
    assert_eq!(preview56.len(), 64);
    let accepted = ReleasePlan::read(&tap_files(&[&name56], &config(&[&name56], "", true)))?;
    assert_eq!(
        accepted.preview.as_ref().map(|p| &p.tap_formulas),
        Some(&names(&[&preview56])?)
    );

    let name57 = "a".repeat(57);
    let expected = TapError::PreviewFormulaName {
        formula: name57.clone(),
    };
    assert_eq!(
        expected.to_string(),
        format!(
            ".velnor/release.toml: [tap] formula {name57:?} plus -preview is not a valid formula name (at most 64 characters)"
        )
    );
    let refused = refusal(&tap_files(&[&name57], &config(&[&name57], "", true)));
    assert_eq!(refused, Some(ReleaseError::Tap(expected)));

    let without_preview =
        ReleasePlan::read(&tap_files(&[&name57], &config(&[&name57], "", false)))?;
    assert_eq!(without_preview.preview, None);
    assert_eq!(
        without_preview.tap.as_ref().map(|t| &t.formulas),
        Some(&names(&[&name57])?)
    );
    Ok(())
}
