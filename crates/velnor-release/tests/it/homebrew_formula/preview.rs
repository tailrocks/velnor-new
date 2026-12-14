// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_release::homebrew::{
    Archive, CrateMetadata, Decision, Existing, ExistingIdentity, FormulaVersion, ReleaseFacts,
    decide, parse_release_urls, render_formula,
};
use velnor_release::{Channel, FormulaConfig, HomebrewError, ReleaseTarget, TapRepo, parse_config};

use super::{
    digest, formula_text, identity, no_version, preview_identity, preview_version, version,
};
use crate::fixture::TestResult;

const PREVIEW_COMMIT: &str = "abcdef0123456789abcdef0123456789abcdef01";
const PREVIEW_TAG: &str = "preview-abcdef0123456789abcdef0123456789abcdef01";
const PLATFORMS: &str = "[formula.platforms]\nmacos-arm64 = \"widget-aarch64-apple-darwin.tar.gz\"\nmacos-x64 = \"widget-x86_64-apple-darwin.tar.gz\"\nlinux-arm64 = \"widget-aarch64-unknown-linux-musl.tar.gz\"\nlinux-x64 = \"widget-x86_64-unknown-linux-musl.tar.gz\"\n";

fn acme_tap() -> TapRepo {
    TapRepo::parse("acme/homebrew-tools").unwrap_or_else(|| unreachable!("a valid tap"))
}

fn widget_metadata() -> CrateMetadata {
    CrateMetadata {
        description: "Build and ship widgets fast.".to_owned(),
        homepage: "https://github.com/acme/widget".to_owned(),
        license: "Apache-2.0".to_owned(),
    }
}

fn widget_pair() -> (FormulaConfig, FormulaConfig) {
    let text = format!(
        "schema = 1\nbot_app = \"acme-tap-bot\"\n\n[[formula]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\ndepends_on = [\"jq\", \"gh\"]\nconflicts_with = [\"widget-preview\"]\n\n{PLATFORMS}\n[[formula]]\nname = \"widget-preview\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{{{ commit }}}}\"\nbin = \"widget\"\ndepends_on = [\"jq\", \"gh\"]\nconflicts_with = [\"widget\"]\nchannel = \"preview\"\n\n{PLATFORMS}"
    );
    let mut formulas = parse_config(&text)
        .unwrap_or_else(|error| unreachable!("{error}"))
        .formulas
        .into_iter();
    let stable = formulas.next().unwrap_or_else(|| unreachable!("widget"));
    let preview = formulas
        .next()
        .unwrap_or_else(|| unreachable!("widget-preview"));
    (stable, preview)
}

fn widget_facts(formula: &FormulaConfig, tag: &str, ver: FormulaVersion) -> ReleaseFacts {
    let archives: BTreeMap<_, _> = formula
        .assets
        .iter()
        .map(|(target, name)| {
            (
                *target,
                Archive {
                    name: name.clone(),
                    sha256: digest(*target),
                },
            )
        })
        .collect();
    ReleaseFacts {
        tag: tag.to_owned(),
        commit: PREVIEW_COMMIT.to_owned(),
        version: ver,
        archives,
    }
}

#[test]
fn widget_and_widget_preview_render_byte_for_byte() -> TestResult {
    let (stable, preview) = widget_pair();
    let tap = acme_tap();
    let metadata = widget_metadata();
    let stable_rendered = render_formula(
        &stable,
        &tap,
        &widget_facts(&stable, "v0.7.0", FormulaVersion::Stable(version("0.7.0"))),
        &metadata,
    )?;
    assert_eq!(stable_rendered, formula_text("widget"));

    let preview_rendered = render_formula(
        &preview,
        &tap,
        &widget_facts(
            &preview,
            PREVIEW_TAG,
            FormulaVersion::Preview(preview_version("0.7.0-preview.12+abcdef0")),
        ),
        &metadata,
    )?;
    assert_eq!(preview_rendered, formula_text("widget-preview"));
    Ok(())
}

#[test]
fn conflicts_with_renders_in_config_file_order() -> TestResult {
    let text = format!(
        "schema = 1\nbot_app = \"acme-tap-bot\"\n\n[[formula]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/release.yml\"\ntag = \"v{{{{ version }}}}\"\ndepends_on = [\"jq\", \"gh\"]\nconflicts_with = [\"z-peer\", \"a-peer\"]\n\n{PLATFORMS}\n[[formula]]\nname = \"z-peer\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{{{ commit }}}}\"\nbin = \"widget\"\nconflicts_with = [\"widget\"]\nchannel = \"preview\"\n\n{PLATFORMS}\n[[formula]]\nname = \"a-peer\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{{{ commit }}}}\"\nbin = \"widget\"\nconflicts_with = [\"widget\"]\nchannel = \"preview\"\n\n{PLATFORMS}"
    );
    let widget = parse_config(&text)?.formulas.remove(0);
    let rendered = render_formula(
        &widget,
        &acme_tap(),
        &widget_facts(&widget, "v0.7.0", FormulaVersion::Stable(version("0.7.0"))),
        &widget_metadata(),
    )?;
    let deps: Vec<&str> = rendered
        .lines()
        .filter_map(|line| line.trim().strip_prefix("depends_on "))
        .collect();
    assert_eq!(deps, ["\"gh\"", "\"jq\""]);
    let conflicts: Vec<&str> = rendered
        .lines()
        .filter_map(|line| line.trim().strip_prefix("conflicts_with "))
        .collect();
    assert_eq!(
        conflicts,
        [
            "\"acme/tools/z-peer\", because: \"both install the same binary\"",
            "\"acme/tools/a-peer\", because: \"both install the same binary\"",
        ]
    );
    Ok(())
}

#[test]
fn parse_release_urls_validates_preview_formulas_strictly() {
    let (stable, preview) = widget_pair();
    let expected = formula_text("widget-preview");
    assert_eq!(
        parse_release_urls(&expected, &preview),
        Ok(preview_identity(PREVIEW_TAG, "0.7.0-preview.12+abcdef0"))
    );

    let wrong_commit = expected.replace("0.7.0-preview.12+abcdef0", "0.7.0-preview.12+1111111");
    assert_eq!(
        parse_release_urls(&wrong_commit, &preview),
        Err(no_version(&preview))
    );

    let missing_version = expected.replace("  version \"0.7.0-preview.12+abcdef0\"\n", "");
    assert_eq!(
        parse_release_urls(&missing_version, &preview),
        Err(no_version(&preview))
    );

    let duplicate_version = expected.replace(
        "  version \"0.7.0-preview.12+abcdef0\"\n",
        "  version \"0.7.0-preview.12+abcdef0\"\n  version \"0.7.0-preview.12+abcdef0\"\n",
    );
    assert_eq!(
        parse_release_urls(&duplicate_version, &preview),
        Err(no_version(&preview))
    );

    let with_tag_hint = expected.replace(".tar.gz\"", ".tar.gz\", tag: \"0.7.0\"");
    assert_eq!(
        parse_release_urls(&with_tag_hint, &preview),
        Err(no_version(&preview))
    );

    let wrong_source = expected.replace("acme/widget/releases", "evil/widget/releases");
    assert_eq!(
        parse_release_urls(&wrong_source, &preview),
        Err(no_version(&preview))
    );

    let stable_with_version = format!("  version \"0.7.0\"\n{}", formula_text("widget"));
    assert_eq!(
        parse_release_urls(&stable_with_version, &stable),
        Err(no_version(&stable))
    );
}

#[test]
fn existing_classify_identifies_opposite_channels_malformed_inputs_and_sentinel() {
    let (stable, preview) = widget_pair();
    let stable_text = formula_text("widget");
    let preview_text = formula_text("widget-preview");

    assert_eq!(
        Existing::classify(&preview_text, &preview),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Preview,
                identity: preview_identity(PREVIEW_TAG, "0.7.0-preview.12+abcdef0"),
            },
            preview_text.clone(),
        ))
    );
    assert_eq!(
        Existing::classify(&preview_text, &stable),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Preview,
                identity: preview_identity(PREVIEW_TAG, "0.7.0-preview.12+abcdef0"),
            },
            preview_text.clone(),
        ))
    );
    assert_eq!(
        Existing::classify(&stable_text, &preview),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                identity: identity("v0.7.0", "0.7.0"),
            },
            stable_text.clone(),
        ))
    );

    let prefixed_stable = stable_text
        .replace(
            "releases/download/v0.7.0/",
            "releases/download/tools-v0.7.0/",
        )
        .replace(".tar.gz\"", ".tar.gz\", tag: \"0.7.0\"");
    assert_eq!(
        Existing::classify(&prefixed_stable, &preview),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                identity: identity("tools-v0.7.0", "0.7.0"),
            },
            prefixed_stable,
        ))
    );

    let malformed_opposite_preview =
        preview_text.replace("  version \"0.7.0-preview.12+abcdef0\"\n", "");
    assert_eq!(
        Existing::classify(&malformed_opposite_preview, &stable),
        Err(no_version(&stable))
    );

    let malformed_opposite_stable = format!("  version \"0.7.0\"\n{stable_text}");
    assert_eq!(
        Existing::classify(&malformed_opposite_stable, &preview),
        Err(no_version(&preview))
    );

    let sentinel = "class WidgetPreview < Formula\n  version \"0.0.0\"\n  url \"https://example.invalid/placeholder.tar.gz\"\n  disable! date: \"2026-01-01\", because: :unmaintained\nend\n";
    assert_eq!(
        Existing::classify(sentinel, &preview),
        Ok(Existing::Sentinel)
    );
}

#[test]
fn decide_orders_preview_versions_and_refuses_downgrades() {
    let (_, preview) = widget_pair();
    let v9 = FormulaVersion::Preview(preview_version("0.7.0-preview.9+aaaaaaa"));
    let v10 = FormulaVersion::Preview(preview_version("0.7.0-preview.10+0000000"));
    let v99 = FormulaVersion::Preview(preview_version("0.7.0-preview.99+bbbbbbb"));
    let v_next_base = FormulaVersion::Preview(preview_version("0.8.0-preview.1+1111111"));
    let v10_other = FormulaVersion::Preview(preview_version("0.7.0-preview.10+fffffff"));

    let present_v9 = Existing::Present(
        ExistingIdentity {
            channel: Channel::Preview,
            identity: preview_identity(
                "preview-aaaaaaa0123456789abcdef0123456789abcdef012",
                "0.7.0-preview.9+aaaaaaa",
            ),
        },
        "v9 bytes".to_owned(),
    );
    let present_v10 = Existing::Present(
        ExistingIdentity {
            channel: Channel::Preview,
            identity: preview_identity(
                "preview-00000000123456789abcdef0123456789abcdef012",
                "0.7.0-preview.10+0000000",
            ),
        },
        "v10 bytes".to_owned(),
    );
    let present_v99 = Existing::Present(
        ExistingIdentity {
            channel: Channel::Preview,
            identity: preview_identity(
                "preview-bbbbbbb0123456789abcdef0123456789abcdef012",
                "0.7.0-preview.99+bbbbbbb",
            ),
        },
        "v99 bytes".to_owned(),
    );
    let present_next = Existing::Present(
        ExistingIdentity {
            channel: Channel::Preview,
            identity: preview_identity(
                "preview-11111110123456789abcdef0123456789abcdef012",
                "0.8.0-preview.1+1111111",
            ),
        },
        "next bytes".to_owned(),
    );

    assert_eq!(
        decide(&present_v9, "v10 bytes", &preview, &v10),
        Ok(Decision::Write)
    );
    assert_eq!(
        decide(&present_v99, "next bytes", &preview, &v_next_base),
        Ok(Decision::Write)
    );
    assert_eq!(
        decide(&present_v10, "v10 bytes", &preview, &v10),
        Ok(Decision::Unchanged)
    );
    assert_eq!(
        decide(&Existing::Sentinel, "v10 bytes", &preview, &v10),
        Ok(Decision::Write)
    );

    assert_eq!(
        decide(&present_v10, "other bytes", &preview, &v10_other),
        Err(HomebrewError::SameVersionChanged {
            formula: "widget-preview".to_owned(),
            version: v10_other,
        })
    );
    assert_eq!(
        decide(&present_v10, "v9 bytes", &preview, &v9),
        Err(HomebrewError::Downgrade {
            formula: "widget-preview".to_owned(),
            existing: Box::new(v10),
            requested: Box::new(v9),
        })
    );
    assert_eq!(
        decide(&present_next, "v99 bytes", &preview, &v99),
        Err(HomebrewError::Downgrade {
            formula: "widget-preview".to_owned(),
            existing: Box::new(v_next_base),
            requested: Box::new(v99),
        })
    );
}

#[test]
fn decide_refuses_channel_switches_in_both_directions() {
    let (stable, preview) = widget_pair();
    let v9 = FormulaVersion::Preview(preview_version("0.7.0-preview.9+aaaaaaa"));
    let present_v9 = Existing::Present(
        ExistingIdentity {
            channel: Channel::Preview,
            identity: preview_identity(
                "preview-aaaaaaa0123456789abcdef0123456789abcdef012",
                "0.7.0-preview.9+aaaaaaa",
            ),
        },
        "v9 bytes".to_owned(),
    );
    let stable_existing = Existing::Present(
        ExistingIdentity {
            channel: Channel::Stable,
            identity: identity("v0.7.0", "0.7.0"),
        },
        "stable".to_owned(),
    );
    let switch_to_preview = decide(&stable_existing, "preview", &preview, &v10_other_const())
        .err()
        .unwrap_or_else(|| unreachable!("expected ChannelChanged"));
    assert_eq!(
        switch_to_preview,
        HomebrewError::ChannelChanged {
            formula: "widget-preview".to_owned(),
        }
    );
    assert_eq!(
        switch_to_preview.to_string(),
        "formula widget-preview cannot change between the stable and the preview channel"
    );

    let switch_to_stable = decide(
        &present_v9,
        "stable",
        &stable,
        &FormulaVersion::Stable(version("0.7.0")),
    )
    .err()
    .unwrap_or_else(|| unreachable!("expected ChannelChanged"));
    assert_eq!(
        switch_to_stable,
        HomebrewError::ChannelChanged {
            formula: "widget".to_owned(),
        }
    );

    let _ = ReleaseTarget::LinuxX64;
    let _ = v9;
}

fn v10_other_const() -> FormulaVersion {
    FormulaVersion::Preview(preview_version("0.7.0-preview.10+fffffff"))
}
