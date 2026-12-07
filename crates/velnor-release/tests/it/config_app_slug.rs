// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{
    ReleaseError, ReleaseFiles, ReleasePlan, RulesetNeedsDefaultApp, ruleset_drift, ruleset_json,
};

use crate::fixture::{TestResult, files, refusal};

fn slug_files(value: &str) -> ReleaseFiles {
    let mut files = files();
    files.release_toml = Some(format!("release_app_slug = {value:?}\n"));
    files
}

#[test]
fn the_release_app_slug_is_a_github_app_slug_and_defaults_to_the_velnor_app() -> TestResult {
    assert_eq!(ReleasePlan::read(&files())?.app_slug(), "velnor-release");
    let longest = "a".repeat(64);
    for accepted in ["jackin-release", "a", "a1-b2", longest.as_str()] {
        assert_eq!(
            ReleasePlan::read(&slug_files(accepted))?.app_slug(),
            accepted
        );
    }
    let too_long = "a".repeat(65);
    for refused in [
        "Jackin-Release",
        "jackin_release",
        "-jackin",
        "jackin-",
        "jackin--release",
        "jackin-release[bot]",
        "github-actions",
        "dependabot",
        "",
        too_long.as_str(),
    ] {
        assert!(
            matches!(
                refusal(&slug_files(refused)),
                Some(ReleaseError::InvalidAppSlug { value }) if value == refused
            ),
            "{refused:?}"
        );
    }
    assert!(matches!(
        refusal(&slug_files("${{ secrets.X }}")),
        Some(ReleaseError::ExpressionInValue { key, .. }) if key == "release_app_slug"
    ));
    Ok(())
}

#[test]
fn a_plan_with_a_custom_app_slug_has_no_tag_rulesets() -> TestResult {
    let plan = ReleasePlan::read(&slug_files("jackin-release"))?;
    let wanted = RulesetNeedsDefaultApp {
        slug: "jackin-release".to_owned(),
    };
    assert_eq!(ruleset_json(&plan), Err(wanted.clone()));
    assert_eq!(ruleset_drift(&plan, "[]"), Err(wanted));
    Ok(())
}
