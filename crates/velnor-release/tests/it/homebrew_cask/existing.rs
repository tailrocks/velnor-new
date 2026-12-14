// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;

use velnor_release::homebrew::{
    Archive, CaskMetadata, Decision, Existing, ExistingIdentity, FormulaVersion, ReleaseFacts,
    decide, parse_cask_release_urls, render_cask,
};
use velnor_release::{
    CaskConfig, Channel, HomebrewError, HomebrewKind, ReleaseTarget, TapRepo, parse_config,
};

use super::{dual_cask, identity, preview_identity, preview_version, sha, version};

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
        let err = Existing::classify_cask(text, &cask)
            .err()
            .unwrap_or_else(|| unreachable!("expected refusal for {text}"));
        assert!(
            matches!(
                err,
                HomebrewError::NoConsistentVersion {
                    kind: HomebrewKind::Cask,
                    ..
                }
            ),
            "{text}"
        );
        let msg = err.to_string();
        assert!(msg.contains("cask ") && !msg.contains("formula "), "{msg}");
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
    let same_err = decide(&same, "tampered", &cask, &newer)
        .err()
        .unwrap_or_else(|| unreachable!("expected SameVersionChanged"));
    assert_eq!(
        same_err,
        HomebrewError::SameVersionChanged {
            kind: HomebrewKind::Cask,
            formula: "widget".to_owned(),
            version: newer.clone(),
        }
    );
    assert!(same_err.to_string().contains("cask ") && !same_err.to_string().contains("formula "));

    let down_err = decide(&ahead, "x", &cask, &newer)
        .err()
        .unwrap_or_else(|| unreachable!("expected Downgrade"));
    assert_eq!(
        down_err,
        HomebrewError::Downgrade {
            kind: HomebrewKind::Cask,
            formula: "widget".to_owned(),
            existing: Box::new(FormulaVersion::Stable(version("0.5.0"))),
            requested: Box::new(newer),
        }
    );
    assert!(down_err.to_string().contains("cask ") && !down_err.to_string().contains("formula "));
}

#[test]
fn decide_enforces_channel_locks_for_casks() {
    let cask = dual_cask();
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
    let ch_err = decide(
        &classified_preview,
        "x",
        &cask,
        &FormulaVersion::Stable(version("0.5.0")),
    )
    .err()
    .unwrap_or_else(|| unreachable!("expected ChannelChanged"));
    assert_eq!(
        ch_err,
        HomebrewError::ChannelChanged {
            kind: HomebrewKind::Cask,
            formula: "widget".to_owned(),
        }
    );
    assert!(ch_err.to_string().contains("cask ") && !ch_err.to_string().contains("formula "));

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
            kind: HomebrewKind::Cask,
            formula: "widget".to_owned(),
        })
    );
}

#[test]
fn classify_and_decide_ignore_caveats_heredoc_decoys_across_delimiters() {
    let mut cask = dual_cask();
    cask.caveats = Some(
        "Check version:\nversion \"0.4.1\" is required\nurl \"https://example.com/fake\"\ndisable! date: \"2026-01-01\""
            .to_owned(),
    );
    let ver = version("1.2.3");
    let release = ReleaseFacts {
        tag: "v1.2.3".to_owned(),
        commit: String::new(),
        version: FormulaVersion::Stable(ver),
        archives: BTreeMap::from([
            (
                ReleaseTarget::MacosArm64,
                Archive {
                    name: "widget-1.2.3-arm64.dmg".to_owned(),
                    sha256: sha('a'),
                },
            ),
            (
                ReleaseTarget::MacosX64,
                Archive {
                    name: "widget-1.2.3-x86_64.dmg".to_owned(),
                    sha256: sha('b'),
                },
            ),
        ]),
    };
    let tap = TapRepo::parse("acme/homebrew-tools").unwrap_or_else(|| unreachable!());
    let meta = CaskMetadata {
        description: "Desktop client.".to_owned(),
        homepage: "https://acme.example".to_owned(),
    };
    let rendered =
        render_cask(&cask, &tap, &release, &meta).unwrap_or_else(|e| unreachable!("{e}"));
    assert_eq!(
        parse_cask_release_urls(&rendered, &cask),
        Ok(identity("v1.2.3", "1.2.3"))
    );
    let classified = Existing::classify_cask(&rendered, &cask);
    assert_eq!(
        classified,
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                identity: identity("v1.2.3", "1.2.3"),
            },
            rendered.clone(),
        ))
    );
    assert_eq!(
        decide(
            &Existing::Absent,
            &rendered,
            &cask,
            &FormulaVersion::Stable(ver)
        ),
        Ok(Decision::Write)
    );

    for opener in ["<<~'EOS'", "<<-EOS", "<<EOS"] {
        let block = format!(
            "cask \"widget\" do\n  version \"1.2.3\"\n  url \"https://github.com/acme/widget/releases/download/v#{{version}}/widget.dmg\"\n  caveats {opener}\n    version \"0.4.1\"\n    url \"https://example.com/fake\"\n  EOS\nend\n"
        );
        assert_eq!(
            parse_cask_release_urls(&block, &cask),
            Ok(identity("v1.2.3", "1.2.3")),
            "{opener}"
        );
    }

    let sentinel = "cask \"widget\" do\n  version \"0.0.0\"\n  url \"https://example.invalid/placeholder.dmg\"\n  caveats <<~EOS\n    version \"1.2.3\"\n    url \"https://github.com/acme/widget/releases/download/v9.9.9/widget.dmg\"\n  EOS\n  disable! date: \"2026-01-01\", because: :unmaintained\nend\n";
    assert_eq!(
        Existing::classify_cask(sentinel, &cask),
        Ok(Existing::Sentinel)
    );
}

#[test]
fn caveats_heredoc_preceding_prefixed_url_spoofed_sentinel_and_unclosed_fail_closed() {
    let cask = dual_cask();
    let preview = preview_cask();
    let prefixed_with_caveats = "cask \"widget\" do\n  version \"0.1.9\"\n  caveats <<~EOS\n    url \"https://github.com/acme/widget/releases/download/other-v#{version}/widget.dmg\"\n  EOS\n  url \"https://github.com/acme/widget/releases/download/tools-v#{version}/#{arch}\"\nend\n";
    assert!(matches!(
        Existing::classify_cask(prefixed_with_caveats, &preview),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                identity: ref id,
            },
            _
        )) if id == &identity("tools-v0.1.9", "0.1.9")
    ));

    let spoofed_sentinel = "cask \"widget\" do\n  version \"0.0.0\"\n  url \"https://github.com/acme/widget/releases/download/v#{version}/widget.dmg\"\n  caveats <<~EOS\n    disable! date: \"2026-01-01\"\n  EOS\nend\n";
    assert!(matches!(
        Existing::classify_cask(spoofed_sentinel, &cask),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                ..
            },
            _
        ))
    ));

    let unclosed_normal = "cask \"widget\" do\n  version \"1.2.3\"\n  url \"https://github.com/acme/widget/releases/download/v#{version}/widget.dmg\"\n  caveats <<~EOS\n    missing terminator\nend\n";
    let unclosed_sentinel = "cask \"widget\" do\n  version \"0.0.0\"\n  url \"https://example.invalid/placeholder.dmg\"\n  disable! date: \"2026-01-01\", because: :unmaintained\n  caveats <<~EOS\n    missing terminator\nend\n";
    let dup_version = "cask \"widget\" do\n  version \"1.2.3\"\n  version \"1.2.3\"\n  url \"https://github.com/acme/widget/releases/download/v#{version}/widget.dmg\"\nend\n";
    let dup_url = "cask \"widget\" do\n  version \"1.2.3\"\n  url \"https://github.com/acme/widget/releases/download/v#{version}/widget.dmg\"\n  url \"https://github.com/acme/widget/releases/download/other-v#{version}/widget.dmg\"\nend\n";
    for bad in [unclosed_normal, unclosed_sentinel, dup_version, dup_url] {
        assert!(
            matches!(
                Existing::classify_cask(bad, &cask),
                Err(HomebrewError::NoConsistentVersion {
                    kind: HomebrewKind::Cask,
                    ..
                })
            ),
            "{bad}"
        );
    }
}
