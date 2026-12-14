// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_release::{
    AppBundle, CaskMetadataSource, CaskProblem, Channel, DEFAULT_MACOS_DEPLOYMENT_TARGET,
    FormulaName, HomebrewError, ReleaseTarget, parse_config,
};

use super::HEADER;
use crate::fixture::TestResult;

const CASK_IDENTITY: &str = "name = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{ version }}\"\napp = \"Widget.app\"\n";
const CASK_ARM: &str = "macos-arm64 = \"widget-arm64.dmg\"\n";
const CASK_INTEL: &str = "macos-x64 = \"widget-x86_64.zip\"\n";

fn cask_doc(extra: &str, platforms: &str) -> String {
    format!("{HEADER}\n[[cask]]\n{CASK_IDENTITY}{extra}\n[cask.platforms]\n{platforms}")
}

fn cask_named(name: &str, extra: &str, platforms: &str) -> String {
    let body = CASK_IDENTITY.replace("widget", name);
    format!("[[cask]]\n{body}{extra}\n[cask.platforms]\n{platforms}")
}

#[test]
fn cask_only_and_shared_name_with_formula_parse_with_defaults() -> TestResult {
    let only = parse_config(&cask_doc("", CASK_ARM))?;
    assert_eq!(only.formulas, []);
    assert_eq!(only.casks.len(), 1);
    let cask = &only.casks[0];
    assert_eq!(cask.name.as_str(), "widget");
    assert_eq!(cask.app, AppBundle::parse("Widget.app").ok_or("bad app")?);
    assert_eq!(cask.display_name, "widget");
    assert_eq!(
        cask.metadata,
        CaskMetadataSource::Manifest("Cargo.toml".to_owned())
    );
    assert_eq!(
        cask.macos_deployment_target,
        DEFAULT_MACOS_DEPLOYMENT_TARGET
    );
    assert_eq!(cask.channel, Channel::Stable);
    assert_eq!(cask.caveats, None);
    assert_eq!(
        cask.assets,
        BTreeMap::from([(ReleaseTarget::MacosArm64, "widget-arm64.dmg".to_owned())])
    );
    for app in ["My App.app", "Jackin Usage.app", "Jackin Usage Monitor.app"] {
        let with_space = format!(
            "{HEADER}\n[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\napp = \"{app}\"\n\n[cask.platforms]\n{CASK_ARM}"
        );
        let cfg = parse_config(&with_space)?;
        assert_eq!(cfg.casks[0].app.as_str(), app);
    }

    let shared = format!(
        "{HEADER}\n[[formula]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\n\n[formula.platforms]\nlinux-x64 = \"widget-linux.tar.gz\"\n\n{}",
        cask_named("widget", "", &format!("{CASK_ARM}{CASK_INTEL}"))
    );
    let parsed = parse_config(&shared)?;
    assert_eq!(parsed.formulas.len(), 1);
    assert_eq!(parsed.casks.len(), 1);
    assert_eq!(parsed.formulas[0].name, parsed.casks[0].name);
    Ok(())
}

#[test]
fn cask_explicit_metadata_display_name_caveats_and_deployment_target() -> TestResult {
    let toml = cask_doc(
        "display_name = \"Widget Studio\"\ndesc = \"Desktop client for Acme\"\nhomepage = \"https://acme.example/widget\"\nmacos_deployment_target = \"14.0\"\ncaveats = \"Line one\\nLine two\"\n",
        &format!("{CASK_ARM}{CASK_INTEL}"),
    );
    let parsed = parse_config(&toml)?;
    let cask = &parsed.casks[0];
    assert_eq!(cask.display_name, "Widget Studio");
    assert_eq!(
        cask.metadata,
        CaskMetadataSource::Explicit {
            desc: "Desktop client for Acme".to_owned(),
            homepage: "https://acme.example/widget".to_owned(),
        }
    );
    assert_eq!(cask.macos_deployment_target, "14.0");
    assert_eq!(cask.caveats.as_deref(), Some("Line one\nLine two"));
    Ok(())
}

#[test]
fn cask_rejects_bad_app_bundles_and_unknown_fields() {
    let bad_apps = [
        "",
        "Widget",
        ".app",
        " .app",
        " Jackin.app",
        "Jackin .app",
        "Jackin  Usage.app",
        "Jackin\tUsage.app",
        "Jackin\nUsage.app",
        "Jackin\u{00A0}Usage.app",
        "dir/Widget.app",
        "..app",
        "Wid..get.app",
        "Wid\"get.app",
        "Wid'get.app",
        "Wid\\get.app",
        "Wid#{x}.app",
        "-Widget.app",
        ".Widget.app",
        "Widget\u{0007}.app",
    ];
    for value in bad_apps {
        let toml = format!(
            "{HEADER}\n[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\napp = {}\n\n[cask.platforms]\n{CASK_ARM}",
            toml::Value::String(value.to_owned())
        );
        assert_eq!(
            parse_config(&toml),
            Err(HomebrewError::Cask {
                cask: "widget".to_owned(),
                problem: CaskProblem::InvalidApp {
                    value: value.to_owned(),
                },
            }),
            "{value:?}"
        );
    }

    let unknown = cask_doc("unknown_key = true\n", CASK_ARM);
    assert!(matches!(
        parse_config(&unknown),
        Err(HomebrewError::InvalidToml { .. })
    ));
}

#[test]
fn cask_rejects_metadata_and_manifest_violations() {
    let cases = [
        ("both empty", HEADER.to_owned(), HomebrewError::NoFormulas),
        (
            "duplicate cask",
            format!(
                "{HEADER}\n{}\n{}",
                cask_named("widget", "", CASK_ARM),
                cask_named("widget", "", CASK_INTEL)
            ),
            HomebrewError::DuplicateCask {
                name: "widget".to_owned(),
            },
        ),
        (
            "desc only",
            cask_doc("desc = \"Only desc\"\n", CASK_ARM),
            HomebrewError::Cask {
                cask: "widget".to_owned(),
                problem: CaskProblem::PartialExplicitMetadata,
            },
        ),
        (
            "homepage only",
            cask_doc("homepage = \"https://acme.example\"\n", CASK_ARM),
            HomebrewError::Cask {
                cask: "widget".to_owned(),
                problem: CaskProblem::PartialExplicitMetadata,
            },
        ),
        (
            "manifest and explicit",
            cask_doc(
                "manifest = \"Cargo.toml\"\ndesc = \"A\"\nhomepage = \"https://a.example\"\n",
                CASK_ARM,
            ),
            HomebrewError::Cask {
                cask: "widget".to_owned(),
                problem: CaskProblem::ConflictingMetadataSources,
            },
        ),
        (
            "traversal manifest",
            cask_doc("manifest = \"../Cargo.toml\"\n", CASK_ARM),
            HomebrewError::Cask {
                cask: "widget".to_owned(),
                problem: CaskProblem::InvalidManifest {
                    path: "../Cargo.toml".to_owned(),
                },
            },
        ),
    ];
    for (label, toml, expected) in cases {
        assert_eq!(parse_config(&toml), Err(expected), "{label}");
    }
}

#[test]
fn cask_rejects_platform_and_asset_violations() {
    let cases = [
        (
            "linux platform",
            cask_doc("", "linux-x64 = \"widget.dmg\"\n"),
            HomebrewError::Cask {
                cask: "widget".to_owned(),
                problem: CaskProblem::UnsupportedPlatform {
                    platform: "linux-x64".to_owned(),
                },
            },
        ),
        (
            "tar.gz asset",
            cask_doc("", "macos-arm64 = \"widget.tar.gz\"\n"),
            HomebrewError::Cask {
                cask: "widget".to_owned(),
                problem: CaskProblem::InvalidAsset {
                    platform: "macos-arm64".to_owned(),
                    asset: "widget.tar.gz".to_owned(),
                },
            },
        ),
        (
            "duplicate asset template",
            cask_doc(
                "",
                "macos-arm64 = \"widget.dmg\"\nmacos-x64 = \"widget.dmg\"\n",
            ),
            HomebrewError::Cask {
                cask: "widget".to_owned(),
                problem: CaskProblem::DuplicateAsset {
                    asset: "widget.dmg".to_owned(),
                },
            },
        ),
        (
            "preview version placeholder",
            cask_doc(
                "tag = \"preview-{{ commit }}\"\nchannel = \"preview\"\n",
                "macos-arm64 = \"widget-{{ version }}.dmg\"\n",
            )
            .replace("tag = \"v{{ version }}\"\n", ""),
            HomebrewError::Cask {
                cask: "widget".to_owned(),
                problem: CaskProblem::PreviewVersionAsset {
                    platform: "macos-arm64".to_owned(),
                    asset: "widget-{{ version }}.dmg".to_owned(),
                },
            },
        ),
    ];
    for (label, toml, expected) in cases {
        assert_eq!(parse_config(&toml), Err(expected), "{label}");
    }
}

#[test]
fn cask_conflicts_enforce_reciprocity_and_reject_formulas() -> TestResult {
    let ok = format!(
        "{HEADER}\n{}\n{}\n{}",
        cask_named(
            "alpha",
            "conflicts_with = [\"gamma\", \"beta\"]\n",
            CASK_ARM
        ),
        cask_named("beta", "conflicts_with = [\"alpha\"]\n", CASK_ARM),
        cask_named("gamma", "conflicts_with = [\"alpha\"]\n", CASK_ARM),
    );
    let parsed = parse_config(&ok)?;
    assert_eq!(
        parsed.casks[0].conflicts_with,
        vec![FormulaName::parse("gamma")?, FormulaName::parse("beta")?]
    );
    let peers: Vec<&str> = parsed
        .cask_conflict_component(&FormulaName::parse("alpha")?)
        .iter()
        .map(|cask| cask.name.as_str())
        .collect();
    assert_eq!(peers, vec!["beta", "gamma"]);

    let formula_ref = format!(
        "{HEADER}\n[[formula]]\nname = \"cli\"\nsource = \"acme/cli\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\n[formula.platforms]\nlinux-x64 = \"cli.tar.gz\"\n\n{}",
        cask_named("widget", "conflicts_with = [\"cli\"]\n", CASK_ARM)
    );
    assert_eq!(
        parse_config(&formula_ref),
        Err(HomebrewError::Cask {
            cask: "widget".to_owned(),
            problem: CaskProblem::FormulaConflict {
                other: "cli".to_owned(),
            },
        })
    );

    let self_conflict = cask_doc("conflicts_with = [\"widget\"]\n", CASK_ARM);
    assert_eq!(
        parse_config(&self_conflict),
        Err(HomebrewError::Cask {
            cask: "widget".to_owned(),
            problem: CaskProblem::SelfConflict,
        })
    );
    Ok(())
}

#[test]
fn cask_rejects_expressions_in_every_field() {
    let expr = "\"${{ github.actor }}\"";
    let base = format!(
        "{HEADER}\n[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\napp = \"Widget.app\"\n\n[cask.platforms]\n{CASK_ARM}"
    );
    let cases = [
        (
            "name",
            base.replace("name = \"widget\"", &format!("name = {expr}")),
        ),
        (
            "source",
            base.replace("source = \"acme/widget\"", &format!("source = {expr}")),
        ),
        (
            "signer",
            base.replace(
                "signer = \".github/workflows/release.yml\"",
                &format!("signer = {expr}"),
            ),
        ),
        (
            "tag",
            base.replace("tag = \"v{{ version }}\"", &format!("tag = {expr}")),
        ),
        (
            "app",
            base.replace("app = \"Widget.app\"", &format!("app = {expr}")),
        ),
        (
            "display_name",
            cask_doc(&format!("display_name = {expr}\n"), CASK_ARM),
        ),
        (
            "manifest",
            cask_doc(&format!("manifest = {expr}\n"), CASK_ARM),
        ),
        (
            "desc",
            cask_doc(
                &format!("desc = {expr}\nhomepage = \"https://acme.example\"\n"),
                CASK_ARM,
            ),
        ),
        (
            "homepage",
            cask_doc(&format!("desc = \"App\"\nhomepage = {expr}\n"), CASK_ARM),
        ),
        (
            "macos_deployment_target",
            cask_doc(&format!("macos_deployment_target = {expr}\n"), CASK_ARM),
        ),
        (
            "conflicts_with",
            cask_doc(&format!("conflicts_with = [{expr}]\n"), CASK_ARM),
        ),
        (
            "caveats",
            cask_doc(&format!("caveats = {expr}\n"), CASK_ARM),
        ),
        (
            "platforms",
            base.replace("widget-arm64.dmg", "${{ github.sha }}.dmg"),
        ),
    ];
    for (field, doc) in cases {
        assert!(
            matches!(
                parse_config(&doc),
                Err(HomebrewError::ExpressionInValue { key, .. }) if key == field
            ),
            "{field}"
        );
    }
}
