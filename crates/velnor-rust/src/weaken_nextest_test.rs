// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use super::nextest;
use crate::weaken::Make;
use velnor_model::Weakening;

fn findings(config: &str) -> Vec<Weakening> {
    let parsed = toml::from_str(config).expect("valid Nextest config");
    let make: &Make<'_> = &|setting, effect| Weakening {
        file: velnor_model::RepoPath::new(".config/nextest.toml").expect("valid repo path"),
        setting,
        effect,
    };
    nextest(&parsed, make)
}

#[test]
fn matching_child_override_re_tightens_inherited_retries() {
    let found = findings(
        r#"
[profile.base]
overrides = [{ filter = "test(x)", retries = 3 }]

[profile.ci]
inherits = "base"
overrides = [{ filter = "test(x)", retries = 0 }]
"#,
    );

    assert!(!found.iter().any(|finding| {
        finding.setting.contains("profile.base.overrides")
            && finding.setting.contains("retries")
    }));
}

#[test]
fn different_child_filter_does_not_cover_inherited_retries() {
    let found = findings(
        r#"
[profile.base]
overrides = [{ filter = "test(x)", retries = 3 }]

[profile.ci]
inherits = "base"
overrides = [{ filter = "test(y)", retries = 0 }]
"#,
    );

    assert!(found.iter().any(|finding| {
        finding.setting.contains("profile.base.overrides")
            && finding.setting.contains("retries")
    }));
}

#[test]
fn inherited_overrides_follow_first_match_order() {
    let found = findings(
        r#"
[profile.base]
overrides = [
    { filter = "test(x)", retries = 3 },
    { filter = "test(x)", retries = 0 },
]

[profile.ci]
inherits = "base"
"#,
    );

    assert!(found.iter().any(|finding| {
        finding.setting.contains("profile.base.overrides")
            && finding.setting.contains("test(x)")
            && finding.setting.contains("retries = 3")
    }));
}

#[test]
fn a_valid_blanket_override_covers_inherited_retries_only() {
    let found = findings(
        r#"
[profile.base]
overrides = [
    { filter = "test(x)", retries = 3 },
    { filter = "test(y)", slow-timeout = { period = "1s", terminate-after = 1, on-timeout = "pass" } },
]

[profile.ci]
inherits = "base"
overrides = [{ filter = "all()", retries = 0 }]
"#,
    );

    assert!(!found.iter().any(|finding| {
        finding.setting.contains("profile.base.overrides")
            && finding.setting.contains("retries")
    }));
    assert!(found.iter().any(|finding| {
        finding.setting.contains("profile.base.overrides")
            && finding.setting.contains("slow-timeout")
    }));
}

#[test]
fn platform_default_filter_is_described_as_a_plain_nextest_behavior() {
    let found = findings(
        r#"
[[profile.default.overrides]]
platform = "cfg(unix)"
default-filter = "test(x)"
"#,
    );

    let warning = found
        .iter()
        .find(|finding| finding.setting.contains("default-filter"))
        .expect("platform default-filter finding");
    assert!(warning.effect.contains("plain nextest run"));
    assert!(warning.effect.contains("generated test step ignores it"));
}
