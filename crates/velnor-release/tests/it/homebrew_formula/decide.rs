// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::homebrew::{Decision, Existing, ExistingIdentity, FormulaVersion, decide};
use velnor_release::{Channel, FormulaConfig, HomebrewError, HomebrewKind};

use super::{
    identity, no_version, taskrock, taskrock_expected, velnor_gen, velnor_gen_expected, version,
};

fn sentinel_text(tag: &str) -> String {
    let base = "https://github.com/tailrocks/taskrock/releases/download";
    format!(
        "class Taskrock < Formula\n  disable! date: \"2026-01-01\", because: :unmaintained\n\n  on_macos do\n    on_arm do\n      url \"{base}/{tag}/taskrock-aarch64-apple-darwin.tar.gz\"\n      sha256 \"{}\"\n    end\n  end\nend\n",
        "0".repeat(64)
    )
}

#[test]
fn the_documented_formulas_are_classified_with_the_release_they_name() {
    let (taskrock, velnor_gen) = (taskrock(), velnor_gen());
    assert_eq!(
        Existing::classify(&taskrock_expected(), &taskrock),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                identity: identity("v0.4.1", "0.4.1"),
            },
            taskrock_expected()
        ))
    );
    assert_eq!(
        Existing::classify(&velnor_gen_expected(), &velnor_gen),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                identity: identity("tools-v0.1.118", "0.1.118"),
            },
            velnor_gen_expected()
        ))
    );
}

#[test]
fn a_formula_text_that_is_not_one_consistent_release_is_refused() {
    let (taskrock, velnor_gen) = (taskrock(), velnor_gen());
    let stable = taskrock_expected();
    let stable = stable.as_str();
    let prefixed = velnor_gen_expected();
    let prefixed = prefixed.as_str();
    let first_url = "url \"https://github.com/tailrocks/taskrock/releases/download/v0.4.1/taskrock-aarch64-apple-darwin.tar.gz\"";
    let table: Vec<(&str, &FormulaConfig, String)> = vec![
        (
            "wrong source",
            &taskrock,
            stable.replace("tailrocks/taskrock/releases", "evil/taskrock/releases"),
        ),
        (
            "malformed url beside valid ones",
            &taskrock,
            stable.replace(
                first_url,
                "url \"https://github.com/tailrocks/taskrock/releases/download/v0.4.1\"",
            ),
        ),
        (
            "mixed tags",
            &taskrock,
            stable.replace(first_url, &first_url.replace("v0.4.1", "v0.4.2")),
        ),
        (
            "leading zero",
            &taskrock,
            stable.replace("v0.4.1", "v0.04.1"),
        ),
        (
            "pre-release suffix",
            &taskrock,
            stable.replace("v0.4.1", "v0.4.1-rc.1"),
        ),
        (
            "no url at all",
            &taskrock,
            "class Taskrock < Formula\nend\n".to_owned(),
        ),
        (
            "a tag option on a plain form",
            &taskrock,
            stable.replace(
                ".tar.gz\"\n      sha256 \"aaaa",
                ".tar.gz\", tag: \"0.4.1\"\n      sha256 \"aaaa",
            ),
        ),
        (
            "a missing tag option on a prefixed form",
            &velnor_gen,
            prefixed.replace(", tag: \"0.1.118\"", ""),
        ),
        (
            "a wrong tag option",
            &velnor_gen,
            prefixed.replacen("tag: \"0.1.118\"", "tag: \"0.1.119\"", 1),
        ),
        (
            "a prefix without v",
            &velnor_gen,
            prefixed.replace("tools-v0.1.118", "tools-0.1.118"),
        ),
        (
            "an explicit version over matching urls",
            &taskrock,
            format!("  version \"9.9.9\"\n{stable}"),
        ),
        (
            "an explicit version beside a disable call",
            &taskrock,
            format!("  version \"9.9.9\"\n{}", sentinel_text("v0.0.0")),
        ),
    ];
    for (case, formula, text) in table {
        assert_eq!(
            Existing::classify(&text, formula),
            Err(no_version(formula)),
            "{case}"
        );
    }
}

#[test]
fn a_disabled_placeholder_formula_is_a_sentinel_and_a_real_release_is_not() {
    let taskrock = taskrock();
    let explicit = "class Taskrock < Formula\n  version \"0.0.0\"\n  url \"https://example.invalid/placeholder.tar.gz\"\n  disable! date: \"2026-01-01\", because: :unmaintained\nend\n";
    assert_eq!(
        Existing::classify(&sentinel_text("v0.0.0"), &taskrock),
        Ok(Existing::Sentinel)
    );
    assert_eq!(
        Existing::classify(explicit, &taskrock),
        Ok(Existing::Sentinel)
    );
    let released = sentinel_text("v0.7.0");
    assert_eq!(
        Existing::classify(&released, &taskrock),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                identity: identity("v0.7.0", "0.7.0"),
            },
            released
        ))
    );
    let undisabled = sentinel_text("v0.0.0")
        .replace("disable! date: \"2026-01-01\", because: :unmaintained", "");
    assert_eq!(
        Existing::classify(&undisabled, &taskrock),
        Ok(Existing::Present(
            ExistingIdentity {
                channel: Channel::Stable,
                identity: identity("v0.0.0", "0.0.0"),
            },
            undisabled
        ))
    );
}

#[test]
fn a_new_release_is_written_over_nothing_a_placeholder_or_an_older_release_only() {
    let taskrock = taskrock();
    let newer = FormulaVersion::Stable(version("0.4.1"));
    let older = Existing::Present(
        ExistingIdentity {
            channel: Channel::Stable,
            identity: identity("v0.4.0", "0.4.0"),
        },
        "old bytes".to_owned(),
    );
    let same = Existing::Present(
        ExistingIdentity {
            channel: Channel::Stable,
            identity: identity("v0.4.1", "0.4.1"),
        },
        "same bytes".to_owned(),
    );
    let ahead = Existing::Present(
        ExistingIdentity {
            channel: Channel::Stable,
            identity: identity("v0.5.0", "0.5.0"),
        },
        "ahead bytes".to_owned(),
    );
    let table = [
        (Existing::Absent, "any", Ok(Decision::Write)),
        (Existing::Sentinel, "any", Ok(Decision::Write)),
        (older, "new bytes", Ok(Decision::Write)),
        (same.clone(), "same bytes", Ok(Decision::Unchanged)),
        (
            same,
            "other bytes",
            Err(HomebrewError::SameVersionChanged {
                kind: HomebrewKind::Formula,
                formula: "taskrock".to_owned(),
                version: newer.clone(),
            }),
        ),
        (
            ahead,
            "other bytes",
            Err(HomebrewError::Downgrade {
                kind: HomebrewKind::Formula,
                formula: "taskrock".to_owned(),
                existing: Box::new(FormulaVersion::Stable(version("0.5.0"))),
                requested: Box::new(newer.clone()),
            }),
        ),
    ];
    for (existing, rendered, expected) in table {
        let actual = decide(&existing, rendered, &taskrock, &newer);
        assert_eq!(actual, expected, "{existing:?}");
        if let Err(err) = actual {
            let msg = err.to_string();
            assert!(msg.contains("formula ") && !msg.contains("cask "), "{msg}");
        }
    }
}
