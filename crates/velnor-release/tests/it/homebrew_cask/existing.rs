// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::homebrew::{Decision, Existing, ExistingIdentity, FormulaVersion, decide};
use velnor_release::{CaskConfig, Channel, HomebrewError, parse_config};

use super::{dual_cask, identity, preview_identity, preview_version, version};

fn prefixed_cask() -> CaskConfig {
    let mut cask = dual_cask();
    cask.tag = velnor_release::TagForm::Prefixed {
        prefix: "tools-".to_owned(),
    };
    cask
}

fn preview_cask() -> CaskConfig {
    let toml = "schema = 1\nbot_app = \"acme-tap-bot\"\n\n[[cask]]\nname = \"widget\"\nsource = \"acme/widget\"\nsigner = \".github/workflows/preview.yml\"\ntag = \"preview-{{ commit }}\"\nchannel = \"preview\"\napp = \"Widget.app\"\n\n[cask.platforms]\nmacos-arm64 = \"widget-arm64.dmg\"\n";
    parse_config(toml)
        .unwrap_or_else(|e| unreachable!("{e}"))
        .casks
        .swap_remove(0)
}

fn sentinel_with(ver: &str, url: &str, disable: bool) -> String {
    let disable_line = if disable {
        "  disable! date: \"2026-01-01\", because: :unmaintained\n"
    } else {
        ""
    };
    format!("cask \"widget\" do\n  version \"{ver}\"\n  url \"{url}\"\n{disable_line}end\n")
}

#[test]
fn classify_cask_handles_sentinel_and_negative_sentinel_cases() {
    let cask = dual_cask();
    let placeholder_url = "https://example.invalid/placeholder.dmg";
    let release_url = "https://github.com/acme/widget/releases/download/v#{version}/widget.dmg";

    assert_eq!(
        Existing::classify_cask(&sentinel_with("0.0.0", placeholder_url, true), &cask),
        Ok(Existing::Sentinel)
    );
    assert_eq!(
        Existing::classify_cask(&sentinel_with("0.0.0", release_url, true), &cask),
        Ok(Existing::Sentinel)
    );
    assert!(matches!(
        Existing::classify_cask(&sentinel_with("0.0.0", placeholder_url, false), &cask),
        Err(HomebrewError::NoConsistentVersion { .. })
    ));
    assert!(matches!(
        Existing::classify_cask(&sentinel_with("0.0.0", release_url, false), &cask),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                ..
            },
            _
        ))
    ));
    assert!(matches!(
        Existing::classify_cask(&sentinel_with("0.7.0", release_url, true), &cask),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                ..
            },
            _
        ))
    ));
    let mismatched = "cask \"widget\" do\n  version \"9.9.9\"\n  url \"https://github.com/acme/widget/releases/download/v0.0.0/widget.dmg\"\n  disable! date: \"2026-01-01\", because: :unmaintained\nend\n";
    assert!(matches!(
        Existing::classify_cask(mismatched, &cask),
        Err(HomebrewError::NoConsistentVersion { .. })
    ));
}

#[test]
fn classify_cask_refuses_inconsistent_or_malformed_releases() {
    let cask = dual_cask();
    let bad_cases = [
        "cask \"widget\" do\n  version \"0.4.1\"\nend\n",
        "cask \"widget\" do\n  url \"https://github.com/acme/widget/releases/download/v0.4.1/widget.dmg\"\nend\n",
        "cask \"widget\" do\n  version \"0.4.1\"\n  url \"https://github.com/evil/widget/releases/download/v0.4.1/widget.dmg\"\nend\n",
        "cask \"widget\" do\n  version \"0.04.1\"\n  url \"https://github.com/acme/widget/releases/download/v0.04.1/widget.dmg\"\nend\n",
        "cask \"widget\" do\n  version \"0.4.1\"\n  url \"https://github.com/acme/widget/releases/download/v0.4.2/widget.dmg\"\nend\n",
        "cask \"widget\" do\n  version \"0.4.1\"\n  version \"0.4.2\"\n  url \"https://github.com/acme/widget/releases/download/v0.4.1/widget.dmg\"\nend\n",
        "cask \"widget\" do\n  version \"0.4.1\"\n  url \"https://github.com/acme/widget/releases/download/v#{version}/#{evil}\"\nend\n",
    ];
    for text in bad_cases {
        assert!(
            matches!(
                Existing::classify_cask(text, &cask),
                Err(HomebrewError::NoConsistentVersion { .. })
            ),
            "{text}"
        );
    }
}

#[test]
fn decide_enforces_ordering_immutability_and_channel_locks_for_casks() {
    let cask = dual_cask();
    let newer = FormulaVersion::Stable(version("0.4.1"));
    let older = Existing::Present(
        ExistingIdentity {
            channel: Channel::Stable,
            identity: identity("v0.4.0", "0.4.0"),
        },
        "old".to_owned(),
    );
    let same = Existing::Present(
        ExistingIdentity {
            channel: Channel::Stable,
            identity: identity("v0.4.1", "0.4.1"),
        },
        "same".to_owned(),
    );
    let ahead = Existing::Present(
        ExistingIdentity {
            channel: Channel::Stable,
            identity: identity("v0.5.0", "0.5.0"),
        },
        "ahead".to_owned(),
    );

    assert_eq!(
        decide(&Existing::Absent, "x", &cask, &newer),
        Ok(Decision::Write)
    );
    assert_eq!(
        decide(&Existing::Sentinel, "x", &cask, &newer),
        Ok(Decision::Write)
    );
    assert_eq!(decide(&older, "x", &cask, &newer), Ok(Decision::Write));
    assert_eq!(
        decide(&same, "same", &cask, &newer),
        Ok(Decision::Unchanged)
    );
    assert_eq!(
        decide(&same, "tampered", &cask, &newer),
        Err(HomebrewError::SameVersionChanged {
            formula: "widget".to_owned(),
            version: newer.clone(),
        })
    );
    assert_eq!(
        decide(&ahead, "x", &cask, &newer),
        Err(HomebrewError::Downgrade {
            formula: "widget".to_owned(),
            existing: Box::new(FormulaVersion::Stable(version("0.5.0"))),
            requested: Box::new(newer),
        })
    );

    let commit = "abcdef0123456789abcdef0123456789abcdef01";
    let preview_text = "cask \"widget\" do\n  version \"0.4.1-preview.1+abcdef0\"\n  url \"https://github.com/acme/widget/releases/download/preview-#{version[-7..]}123456789abcdef0123456789abcdef01/widget.dmg\"\nend\n".to_owned();
    let classified_preview =
        Existing::classify_cask(&preview_text, &cask).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        classified_preview,
        Existing::Present(
            ExistingIdentity {
                channel: Channel::Preview,
                identity: preview_identity(&format!("preview-{commit}"), "0.4.1-preview.1+abcdef0"),
            },
            preview_text
        )
    );
    assert_eq!(
        decide(
            &classified_preview,
            "x",
            &cask,
            &FormulaVersion::Stable(version("0.5.0"))
        ),
        Err(HomebrewError::ChannelChanged {
            formula: "widget".to_owned(),
        })
    );

    let prefixed = prefixed_cask();
    let prefixed_text = "cask \"widget\" do\n  version \"0.1.9\"\n  url \"https://github.com/acme/widget/releases/download/tools-v#{version}/#{arch}\"\nend\n";
    let preview = preview_cask();
    let classified_stable =
        Existing::classify_cask(prefixed_text, &preview).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        decide(
            &classified_stable,
            "x",
            &prefixed,
            &FormulaVersion::Preview(preview_version("0.1.10-preview.1+abcdef0"))
        ),
        Err(HomebrewError::ChannelChanged {
            formula: "widget".to_owned(),
        })
    );
}
