// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::MacosVersion;

#[test]
fn the_grammar_is_two_ascii_components_with_major_at_least_ten() {
    let version = MacosVersion::parse("11.0");
    assert_eq!(
        version,
        Some(MacosVersion {
            major: 11,
            minor: 0
        })
    );
    assert_eq!(version.map(|v| v.to_string()).as_deref(), Some("11.0"));
    assert_eq!(
        MacosVersion::parse("10.15"),
        Some(MacosVersion {
            major: 10,
            minor: 15
        })
    );
    for refused in [
        "",
        "11",
        "11.0.1",
        "9.0",
        "9.9",
        "011.0",
        "1.100",
        "11.",
        ".0",
        "+11.0",
        "11.-1",
        "11.0 ",
        " 11.0",
        "\u{661}\u{661}.0",
        "a.b",
    ] {
        assert_eq!(MacosVersion::parse(refused), None, "{refused:?}");
    }
}

#[test]
fn versions_order_by_major_then_minor() {
    assert!(MacosVersion::parse("10.15") < MacosVersion::parse("11.0"));
    assert!(MacosVersion::parse("26.0") > MacosVersion::parse("15.9"));
}
