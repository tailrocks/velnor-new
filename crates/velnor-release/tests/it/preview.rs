// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::{
    DEFAULT_PREVIEW_KEEP, FamilyError, PreviewError, PreviewPlan, ReleaseError, ReleaseFiles,
    ReleasePlan,
};

use crate::fixture::{TestResult, plz_edited, refusal};

const BASE_FAMILY: &str = r#"family_tag = "tools-v{{ version }}"
attest = true

[[binaries]]
package = "app"
"#;

fn with_release_toml(toml: &str) -> Result<ReleaseFiles, String> {
    let mut f = plz_edited("name = \"app\"", "name = \"app\"\nrelease = false")?;
    f.release_toml = Some(toml.to_owned());
    Ok(f)
}

#[test]
fn no_preview_table_leaves_plan_none() -> TestResult {
    let plan = ReleasePlan::read(&with_release_toml(BASE_FAMILY)?)?;
    assert_eq!(plan.preview, None);
    Ok(())
}

#[test]
fn preview_defaults_and_keep_boundaries() -> TestResult {
    assert_eq!(DEFAULT_PREVIEW_KEEP, 20);
    for (extra, expected) in [
        ("[preview]\n", 20),
        ("[preview]\nkeep = 1\n", 1),
        ("[preview]\nkeep = 100\n", 100),
    ] {
        let plan = ReleasePlan::read(&with_release_toml(&format!("{BASE_FAMILY}\n{extra}"))?)?;
        assert_eq!(
            plan.preview,
            Some(PreviewPlan {
                keep: expected,
                tap_formulas: Vec::new(),
                tap_casks: Vec::new(),
            })
        );
    }
    Ok(())
}

#[test]
fn preview_allows_tag_push_trigger() -> TestResult {
    let toml = format!("family_trigger = \"tag_push\"\n{BASE_FAMILY}\n[preview]\nkeep = 5\n");
    let plan = ReleasePlan::read(&with_release_toml(&toml)?)?;
    assert_eq!(
        plan.preview,
        Some(PreviewPlan {
            keep: 5,
            tap_formulas: Vec::new(),
            tap_casks: Vec::new(),
        })
    );
    Ok(())
}

#[test]
fn preview_without_family_tag_is_refused_before_family_options() -> TestResult {
    for toml in [
        "[preview]\n",
        "[preview]\nkeep = 0\n",
        "attest = true\n[preview]\n",
        "family_trigger = \"tag_push\"\ncommit_file = true\n[preview]\n",
    ] {
        let error = refusal(&with_release_toml(toml)?);
        assert_eq!(
            error,
            Some(ReleaseError::Family(FamilyError::NeedsFamilyTag {
                key: "preview",
            })),
            "{toml}"
        );
    }
    Ok(())
}

#[test]
fn preview_accepts_unversioned_asset_name_and_commit_file_and_requires_binaries() -> TestResult {
    let ok_toml = "family_tag = \"tools-v{{ version }}\"\nattest = true\ncommit_file = true\n\n[[binaries]]\npackage = \"app\"\nasset_name = \"{{ bin }}-{{ platform }}\"\n\n[preview]\n";
    let plan = ReleasePlan::read(&with_release_toml(ok_toml)?)?;
    assert_eq!(
        plan.preview,
        Some(PreviewPlan {
            keep: 20,
            tap_formulas: Vec::new(),
            tap_casks: Vec::new(),
        })
    );

    let empty_binaries = "family_tag = \"tools-v{{ version }}\"\nattest = true\n[preview]\n";
    let error = refusal(&with_release_toml(empty_binaries)?);
    assert_eq!(
        error,
        Some(ReleaseError::Family(FamilyError::WithoutBinaries))
    );
    Ok(())
}

#[test]
fn preview_requires_attest_true() -> TestResult {
    for toml in [
        "family_tag = \"tools-v{{ version }}\"\n\n[[binaries]]\npackage = \"app\"\n\n[preview]\n",
        "family_tag = \"tools-v{{ version }}\"\nattest = false\n\n[[binaries]]\npackage = \"app\"\n\n[preview]\n",
    ] {
        let error = refusal(&with_release_toml(toml)?);
        assert_eq!(
            error,
            Some(ReleaseError::Preview(PreviewError::NeedsAttest)),
            "{toml}"
        );
    }
    Ok(())
}

#[test]
fn preview_keep_out_of_range_is_refused() -> TestResult {
    for value in [0_i64, -1, 101, 256] {
        let toml = format!("{BASE_FAMILY}\n[preview]\nkeep = {value}\n");
        let error = refusal(&with_release_toml(&toml)?);
        assert_eq!(
            error,
            Some(ReleaseError::Preview(PreviewError::Keep { value })),
            "keep = {value}"
        );
    }
    Ok(())
}

#[test]
fn preview_refuses_incompatible_binary_options() -> TestResult {
    let cases = [
        ("format = \"raw\"", "format = \"raw\""),
        (
            "asset_name = \"app-{{ version }}-{{ platform }}\"",
            "an asset_name that holds {{ version }}",
        ),
        ("smoke = true", "smoke = true"),
        (
            "optional_platforms = [\"macos-arm64\"]",
            "optional_platforms",
        ),
    ];
    for (line, expected_what) in cases {
        let toml = format!("{BASE_FAMILY}{line}\n\n[preview]\n");
        let error = refusal(&with_release_toml(&toml)?);
        assert_eq!(
            error,
            Some(ReleaseError::Preview(PreviewError::BinaryKey {
                package: "app".to_owned(),
                what: expected_what,
            })),
            "{line}"
        );
    }
    Ok(())
}

#[test]
fn preview_refuses_checksums_file() -> TestResult {
    let toml = format!("checksums_file = \"tools.sha256\"\n{BASE_FAMILY}\n[preview]\n");
    let error = refusal(&with_release_toml(&toml)?);
    assert_eq!(
        error,
        Some(ReleaseError::Preview(PreviewError::ChecksumsFile))
    );
    Ok(())
}

#[test]
fn preview_refuses_checks() -> TestResult {
    let checks = [
        "[[checks]]\nname = \"smoke-gate\"\nbefore = \"tag\"\nrun = \"exit 1\"\n",
        "[[checks]]\nname = \"smoke-gate\"\nbefore = \"publish\"\nartifacts = [\"app-linux-x64\"]\nrun = \"exit 1\"\n",
    ];
    for check in checks {
        let without_preview = format!("{BASE_FAMILY}\n{check}");
        assert_eq!(
            refusal(&with_release_toml(&without_preview)?),
            None,
            "{check}"
        );
        let with_preview = format!("{BASE_FAMILY}\n[preview]\n\n{check}");
        assert_eq!(
            refusal(&with_release_toml(&with_preview)?),
            Some(ReleaseError::Preview(PreviewError::Checks)),
            "{check}"
        );
    }
    Ok(())
}

#[test]
fn preview_refuses_unknown_key_and_wrong_type() -> TestResult {
    for bad in [
        "[preview]\nunknown = 1\n",
        "[preview]\nkeep = \"5\"\n",
        "preview = true\n",
    ] {
        let toml = format!("{BASE_FAMILY}\n{bad}");
        let error = refusal(&with_release_toml(&toml)?);
        assert!(
            matches!(error, Some(ReleaseError::InvalidToml { .. })),
            "{bad}: {error:?}"
        );
    }
    Ok(())
}

#[test]
fn preview_error_messages_name_release_toml_and_cause() {
    assert!(
        PreviewError::NeedsAttest
            .to_string()
            .contains("attest = true")
    );
    assert!(
        PreviewError::Keep { value: 0 }
            .to_string()
            .contains("from 1 to 100")
    );
    assert!(
        PreviewError::BinaryKey {
            package: "app".to_owned(),
            what: "smoke = true",
        }
        .to_string()
        .contains("smoke = true on binary app")
    );
    assert!(
        PreviewError::ChecksumsFile
            .to_string()
            .contains("checksums_file")
    );
    assert!(PreviewError::Checks.to_string().contains("[[checks]]"));
}
