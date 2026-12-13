// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::fmt::Write as _;

use velnor_release::{
    FamilyError, FormulaName, ReleaseError, ReleaseFiles, ReleasePlan, TapError, TapPlan, TapRepo,
};

use crate::fixture::{TestResult, files, refusal};

const HEADER: &str =
    "family_tag = \"tools-v{{ version }}\"\nfamily_trigger = \"tag_push\"\nattest = true\n";
const APP_TAP: &str = "[[binaries]]\npackage = \"app\"\n[tap]\nrepo = \"acme/homebrew-tools\"\n";

fn plz(packages: &[&str]) -> String {
    let mut text = "[workspace]\ngit_tag_name = \"{{ package }}-v{{ version }}\"\ngit_release_draft = true\nrelease_always = false\nsemver_check = false\npublish_no_verify = true\npublish_timeout = \"5m\"\ngit_only = true\n".to_owned();
    for package in packages {
        let _ = writeln!(text, "\n[[package]]\nname = \"{package}\"\nrelease = false");
    }
    text
}

fn tap_files(packages: &[&str], toml: &str) -> ReleaseFiles {
    let mut input = files();
    input.release_plz_toml.insert(".".to_owned(), plz(packages));
    input.release_toml = Some(toml.to_owned());
    input
}

fn app_refusal(tap_section: &str) -> Option<ReleaseError> {
    refusal(&tap_files(
        &["app"],
        &format!("{HEADER}[[binaries]]\npackage = \"app\"\n{tap_section}"),
    ))
}

fn tap_refusal(extra_tap_lines: &str) -> Option<ReleaseError> {
    app_refusal(&format!(
        "[tap]\nrepo = \"acme/homebrew-tools\"\n{extra_tap_lines}"
    ))
}

fn binaries(packages: &[&str]) -> String {
    packages.iter().fold(String::new(), |mut out, package| {
        let _ = writeln!(out, "[[binaries]]\npackage = \"{package}\"");
        out
    })
}

fn names(items: &[&str]) -> Result<Vec<FormulaName>, Box<dyn std::error::Error>> {
    items
        .iter()
        .map(|item| Ok(FormulaName::parse(item)?))
        .collect()
}

#[test]
fn tap_plan_resolves_defaults_custom_keys_and_valid_mixed_families() -> TestResult {
    let one = ReleasePlan::read(&tap_files(&["app"], &format!("{HEADER}{APP_TAP}")))?;
    assert_eq!(
        one.tap,
        Some(TapPlan {
            repo: TapRepo::parse("acme/homebrew-tools").ok_or("bad tap repo")?,
            formulas: names(&["app"])?,
            app_id_secret: "TAP_DISPATCH_APP_ID".to_owned(),
            app_key_secret: "TAP_DISPATCH_APP_PRIVATE_KEY".to_owned(),
        })
    );
    assert_eq!(
        one.tap.as_ref().map(|t| t.repo.install_name("widget")),
        Some("acme/tools/widget".to_owned())
    );

    let two = ReleasePlan::read(&tap_files(
        &["first", "second"],
        &format!(
            "{HEADER}{}[tap]\nrepo = \"acme/homebrew-tools\"\n",
            binaries(&["first", "second"])
        ),
    ))?;
    assert_eq!(
        two.tap.as_ref().map(|t| t.formulas.clone()),
        Some(names(&["first", "second"])?)
    );

    let subset = ReleasePlan::read(&tap_files(
        &["tablerock", "tablerock-admin"],
        &format!(
            "{HEADER}{}[tap]\nrepo = \"acme/homebrew-custom\"\nformulas = [\"tablerock\"]\napp_id_secret = \"CUSTOM_ID\"\napp_key_secret = \"CUSTOM_KEY\"\n",
            binaries(&["tablerock", "tablerock-admin"])
        ),
    ))?;
    assert_eq!(
        subset.tap,
        Some(TapPlan {
            repo: TapRepo::parse("acme/homebrew-custom").ok_or("bad tap repo")?,
            formulas: names(&["tablerock"])?,
            app_id_secret: "CUSTOM_ID".to_owned(),
            app_key_secret: "CUSTOM_KEY".to_owned(),
        })
    );

    let mixed_raw = ReleasePlan::read(&tap_files(
        &["app", "helper"],
        &format!(
            "{HEADER}[[binaries]]\npackage = \"app\"\n[[binaries]]\npackage = \"helper\"\nformat = \"raw\"\nplatforms = [\"macos-arm64\"]\n[tap]\nrepo = \"acme/homebrew-tools\"\nformulas = [\"app\"]\n"
        ),
    ))?;
    assert_eq!(
        mixed_raw.tap.as_ref().map(|t| t.formulas.clone()),
        Some(names(&["app"])?)
    );

    let mixed_ambiguous = ReleasePlan::read(&tap_files(
        &["cli", "one", "two"],
        &format!(
            "{HEADER}[[binaries]]\npackage = \"cli\"\n[[binaries]]\npackage = \"one\"\nbin = \"widget\"\nasset_name = \"one-{{{{ platform }}}}\"\n[[binaries]]\npackage = \"two\"\nbin = \"widget\"\nasset_name = \"two-{{{{ platform }}}}\"\n[tap]\nrepo = \"acme/homebrew-tools\"\nformulas = [\"cli\"]\n"
        ),
    ))?;
    assert_eq!(
        mixed_ambiguous.tap.as_ref().map(|t| t.formulas.clone()),
        Some(names(&["cli"])?)
    );

    let prefixed_date = ReleasePlan::read(&tap_files(
        &["widget"],
        &format!(
            "{HEADER}[[binaries]]\npackage = \"widget\"\nasset_name = \"widget-2026-11-28-{{{{ platform }}}}\"\n[tap]\nrepo = \"acme/homebrew-tools\"\n"
        ),
    ))?;
    assert_eq!(
        prefixed_date.tap.as_ref().map(|t| t.formulas.clone()),
        Some(names(&["widget"])?)
    );

    let fifty_names: Vec<String> = (0..50).map(|i| format!("app{i:02}")).collect();
    let fifty_refs: Vec<&str> = fifty_names.iter().map(String::as_str).collect();
    let fifty = ReleasePlan::read(&tap_files(
        &fifty_refs,
        &format!(
            "{HEADER}{}[tap]\nrepo = \"acme/homebrew-tools\"\n",
            binaries(&fifty_refs)
        ),
    ))?;
    assert_eq!(fifty.tap.as_ref().map(|t| t.formulas.len()), Some(50));
    Ok(())
}

#[test]
fn tap_refuses_invalid_repositories_and_names() {
    for bad_repo in [
        "tailrocks/tap",
        "tailrocks/homebrew-",
        "homebrew-tap",
        "a/b/homebrew-c",
        "acme/homebrew-..",
        "acme/homebrew-homebrew-tools",
    ] {
        assert_eq!(
            app_refusal(&format!("[tap]\nrepo = \"{bad_repo}\"\n")),
            Some(ReleaseError::Tap(TapError::InvalidRepo {
                value: bad_repo.to_owned()
            })),
            "{bad_repo}"
        );
    }

    assert!(matches!(
        app_refusal("[tap]\n"),
        Some(ReleaseError::InvalidToml { file, .. }) if file == ".velnor/release.toml"
    ));

    for (expected_key, tap_section) in [
        ("tap.repo", "[tap]\nrepo = \"${{ github.repository }}\"\n"),
        (
            "tap.formulas",
            "[tap]\nrepo = \"acme/homebrew-tools\"\nformulas = [\"${{ inputs.f }}\"]\n",
        ),
        (
            "tap.app_id_secret",
            "[tap]\nrepo = \"acme/homebrew-tools\"\napp_id_secret = \"${{ vars.ID }}\"\n",
        ),
        (
            "tap.app_key_secret",
            "[tap]\nrepo = \"acme/homebrew-tools\"\napp_key_secret = \"${{ vars.KEY }}\"\n",
        ),
    ] {
        assert!(matches!(
            app_refusal(tap_section),
            Some(ReleaseError::ExpressionInValue { key, .. }) if key == expected_key
        ));
    }
}

#[test]
fn tap_refuses_invalid_formulas_and_binary_shapes() {
    assert_eq!(
        tap_refusal("formulas = []\n"),
        Some(ReleaseError::Tap(TapError::EmptyFormulas))
    );
    assert_eq!(
        tap_refusal("formulas = [\"nope\"]\n"),
        Some(ReleaseError::Tap(TapError::UnknownFormula {
            value: "nope".to_owned()
        }))
    );
    assert_eq!(
        refusal(&tap_files(
            &["pkg"],
            &format!(
                "{HEADER}[[binaries]]\npackage = \"pkg\"\nbin = \"other\"\n[tap]\nrepo = \"acme/homebrew-tools\"\nformulas = [\"pkg\"]\n"
            )
        )),
        Some(ReleaseError::Tap(TapError::UnknownFormula {
            value: "pkg".to_owned()
        }))
    );
    assert_eq!(
        tap_refusal("formulas = [\"app\", \"app\"]\n"),
        Some(ReleaseError::Tap(TapError::DuplicateFormula {
            value: "app".to_owned()
        }))
    );
    assert_eq!(
        tap_refusal("formulas = [\"App\"]\n"),
        Some(ReleaseError::Tap(TapError::InvalidFormulaName {
            value: "App".to_owned()
        }))
    );
    for bad_bin in ["tool-", "my_tool"] {
        assert_eq!(
            refusal(&tap_files(
                &["app"],
                &format!(
                    "{HEADER}[[binaries]]\npackage = \"app\"\nbin = \"{bad_bin}\"\n[tap]\nrepo = \"acme/homebrew-tools\"\n"
                )
            )),
            Some(ReleaseError::Tap(TapError::InvalidFormulaName {
                value: bad_bin.to_owned()
            }))
        );
    }

    let shared = format!(
        "{HEADER}[[binaries]]\npackage = \"one\"\nbin = \"widget\"\nasset_name = \"one-{{{{ platform }}}}\"\n[[binaries]]\npackage = \"two\"\nbin = \"widget\"\nasset_name = \"two-{{{{ platform }}}}\"\n[tap]\nrepo = \"acme/homebrew-tools\"\n"
    );
    for extra in ["", "formulas = [\"widget\"]\n"] {
        assert_eq!(
            refusal(&tap_files(&["one", "two"], &format!("{shared}{extra}"))),
            Some(ReleaseError::Tap(TapError::AmbiguousFormula {
                value: "widget".to_owned()
            }))
        );
    }

    let fifty_one: Vec<String> = (0..51).map(|i| format!("app{i:02}")).collect();
    let fifty_one_refs: Vec<&str> = fifty_one.iter().map(String::as_str).collect();
    assert_eq!(
        refusal(&tap_files(
            &fifty_one_refs,
            &format!(
                "{HEADER}{}[tap]\nrepo = \"acme/homebrew-tools\"\n",
                binaries(&fifty_one_refs)
            ),
        )),
        Some(ReleaseError::Tap(TapError::TooManyFormulas { count: 51 }))
    );
}

#[test]
fn tap_refuses_bad_secrets_and_family_options() {
    for bad in ["lower_case", "GITHUB_X", "1APP"] {
        assert_eq!(
            tap_refusal(&format!("app_id_secret = \"{bad}\"\n")),
            Some(ReleaseError::Tap(TapError::InvalidSecretName {
                key: "app_id_secret",
                value: bad.to_owned()
            }))
        );
        assert_eq!(
            tap_refusal(&format!("app_key_secret = \"{bad}\"\n")),
            Some(ReleaseError::Tap(TapError::InvalidSecretName {
                key: "app_key_secret",
                value: bad.to_owned()
            }))
        );
    }
    for equal_cfg in [
        "app_id_secret = \"SAME\"\napp_key_secret = \"SAME\"\n",
        "app_id_secret = \"TAP_DISPATCH_APP_PRIVATE_KEY\"\n",
        "app_key_secret = \"TAP_DISPATCH_APP_ID\"\n",
    ] {
        assert_eq!(
            tap_refusal(equal_cfg),
            Some(ReleaseError::Tap(TapError::SecretsMatch))
        );
    }

    for no_family in [
        APP_TAP,
        &format!("family_trigger = \"tag_push\"\nattest = true\n{APP_TAP}"),
    ] {
        assert_eq!(
            refusal(&tap_files(&["app"], no_family)),
            Some(ReleaseError::Family(FamilyError::NeedsFamilyTag {
                key: "tap"
            }))
        );
    }
    assert_eq!(
        refusal(&tap_files(
            &["app"],
            &format!(
                "family_tag = \"tools-v{{{{ version }}}}\"\nfamily_trigger = \"tag_push\"\n{APP_TAP}"
            )
        )),
        Some(ReleaseError::Tap(TapError::NeedsAttest))
    );
    assert_eq!(
        refusal(&tap_files(
            &["app"],
            &format!("family_tag = \"tools-v{{{{ version }}}}\"\nattest = true\n{APP_TAP}")
        )),
        Some(ReleaseError::Tap(TapError::NeedsTagPush))
    );
    assert_eq!(
        refusal(&tap_files(
            &["app"],
            &format!(
                "family_tag = \"widget-v{{{{ version }}}}-final\"\nfamily_trigger = \"tag_push\"\nattest = true\n{APP_TAP}"
            )
        )),
        Some(ReleaseError::Tap(TapError::InvalidFamilyTag {
            value: "widget-v{{ version }}-final".to_owned()
        }))
    );
}

#[test]
fn tap_refuses_bad_platforms_and_assets() {
    assert_eq!(
        refusal(&tap_files(
            &["app"],
            &format!(
                "{HEADER}[[binaries]]\npackage = \"app\"\nformat = \"raw\"\n[tap]\nrepo = \"acme/homebrew-tools\"\n"
            )
        )),
        Some(ReleaseError::Tap(TapError::NeedsArchiveFormat {
            value: "app".to_owned()
        }))
    );
    for bad_platform in [
        "platforms = [\"macos-arm64\"]",
        "platforms = [\"linux-x64\", \"macos-arm64\"]\noptional_platforms = [\"linux-x64\"]",
    ] {
        assert_eq!(
            refusal(&tap_files(
                &["app"],
                &format!(
                    "{HEADER}[[binaries]]\npackage = \"app\"\n{bad_platform}\n[tap]\nrepo = \"acme/homebrew-tools\"\n"
                )
            )),
            Some(ReleaseError::Tap(TapError::NeedsLinuxX64 {
                value: "app".to_owned()
            }))
        );
    }
    for tag in ["v{{ version }}", "{{ version }}"] {
        assert_eq!(
            refusal(&tap_files(
                &["widget"],
                &format!(
                    "family_tag = \"{tag}\"\nfamily_trigger = \"tag_push\"\nattest = true\n[[binaries]]\npackage = \"widget\"\nasset_name = \"widget-2026-11-28-{{{{ platform }}}}\"\n[tap]\nrepo = \"acme/homebrew-tools\"\n"
                )
            )),
            Some(ReleaseError::Tap(TapError::InvalidAssetName {
                value: "widget".to_owned(),
                asset: "widget-2026-11-28-linux-x64.tar.gz".to_owned(),
            }))
        );
    }
}
