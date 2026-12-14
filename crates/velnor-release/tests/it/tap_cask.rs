// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{
    FormulaName, PreviewPlan, ReleaseError, ReleasePlan, TapError, TapPlan, TapRepo,
};

use crate::fixture::{TestResult, plz_edited, refusal};

const HEADER: &str =
    "family_tag = \"v{{ version }}\"\nattest = true\nfamily_trigger = \"tag_push\"\n";

fn doc(body: &str) -> Result<velnor_release::ReleaseFiles, String> {
    let mut files = plz_edited("name = \"app\"", "name = \"app\"\nrelease = false")?;
    files.release_toml = Some(format!("{HEADER}{body}"));
    Ok(files)
}

fn names(items: &[&str]) -> Result<Vec<FormulaName>, String> {
    items
        .iter()
        .map(|item| FormulaName::parse(item).map_err(|error| error.to_string()))
        .collect()
}

#[test]
fn tap_supports_cask_only_and_mixed_formula_plus_cask() -> TestResult {
    let macos_only = "[[binaries]]\npackage = \"app\"\nplatforms = [\"macos-arm64\", \"macos-x64\"]\n\n[tap]\nrepo = \"acme/homebrew-tools\"\ncasks = [\"app-desktop\"]\n\n[preview]\n";
    let plan = ReleasePlan::read(&doc(macos_only)?)?;
    assert_eq!(
        plan.tap,
        Some(TapPlan {
            repo: TapRepo::parse("acme/homebrew-tools").ok_or("bad repo")?,
            formulas: Vec::new(),
            casks: names(&["app-desktop"])?,
            app_id_secret: "TAP_DISPATCH_APP_ID".to_owned(),
            app_key_secret: "TAP_DISPATCH_APP_PRIVATE_KEY".to_owned(),
        })
    );
    assert_eq!(
        plan.preview,
        Some(PreviewPlan {
            keep: 20,
            tap_formulas: Vec::new(),
            tap_casks: names(&["app-desktop-preview"])?,
        })
    );

    let both = "[[binaries]]\npackage = \"app\"\n\n[tap]\nrepo = \"acme/homebrew-tools\"\nformulas = [\"app\"]\ncasks = [\"app\", \"app-gui\"]\n\n[preview]\nkeep = 5\n";
    let both_plan = ReleasePlan::read(&doc(both)?)?;
    assert_eq!(
        both_plan.tap.as_ref().map(|t| (&t.formulas, &t.casks)),
        Some((&names(&["app"])?, &names(&["app", "app-gui"])?))
    );
    assert_eq!(
        both_plan.preview,
        Some(PreviewPlan {
            keep: 5,
            tap_formulas: names(&["app-preview"])?,
            tap_casks: names(&["app-preview", "app-gui-preview"])?,
        })
    );
    Ok(())
}

#[test]
fn tap_refuses_invalid_empty_duplicate_expression_and_preview_collisions_in_casks() -> TestResult {
    let cases = [
        (
            "empty casks",
            "[[binaries]]\npackage = \"app\"\n[tap]\nrepo = \"acme/homebrew-tools\"\ncasks = []\n",
            ReleaseError::Tap(TapError::EmptyCasks),
        ),
        (
            "bad cask name",
            "[[binaries]]\npackage = \"app\"\n[tap]\nrepo = \"acme/homebrew-tools\"\ncasks = [\"BadName\"]\n",
            ReleaseError::Tap(TapError::InvalidCaskName {
                value: "BadName".to_owned(),
            }),
        ),
        (
            "duplicate cask",
            "[[binaries]]\npackage = \"app\"\n[tap]\nrepo = \"acme/homebrew-tools\"\ncasks = [\"app\", \"app\"]\n",
            ReleaseError::Tap(TapError::DuplicateCask {
                value: "app".to_owned(),
            }),
        ),
        (
            "expression in casks",
            "[[binaries]]\npackage = \"app\"\n[tap]\nrepo = \"acme/homebrew-tools\"\ncasks = [\"${{ github.actor }}\"]\n",
            ReleaseError::ExpressionInValue {
                key: "tap.casks".to_owned(),
                value: "${{ github.actor }}".to_owned(),
            },
        ),
        (
            "preview cask collision",
            "[[binaries]]\npackage = \"app\"\n[tap]\nrepo = \"acme/homebrew-tools\"\ncasks = [\"app\", \"app-preview\"]\n[preview]\n",
            ReleaseError::Tap(TapError::PreviewCaskCollision {
                cask: "app".to_owned(),
                preview: "app-preview".to_owned(),
            }),
        ),
        (
            "too many casks",
            &format!(
                "[[binaries]]\npackage = \"app\"\n[tap]\nrepo = \"acme/homebrew-tools\"\ncasks = [{}]\n",
                (0..51)
                    .map(|i| format!("\"c-{i}\""))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            ReleaseError::Tap(TapError::TooManyCasks { count: 51 }),
        ),
    ];
    for (label, body, expected) in cases {
        assert_eq!(refusal(&doc(body)?), Some(expected), "{label}");
    }
    Ok(())
}
