// SPDX-FileCopyrightText: 2026 Alexey Zhokhov
// SPDX-License-Identifier: Apache-2.0

use velnor_release::homebrew::Version;
use velnor_release::{PreviewVersion, PreviewVersionError};

const FULL_COMMIT: &str = "abcdef0123456789abcdef0123456789abcdef01";

#[test]
fn parse_and_display_round_trip_valid_preview_versions() -> Result<(), PreviewVersionError> {
    let cases = [
        ("0.0.0-preview.1+0000000", 0, 0, 0, 1),
        ("1.2.3-preview.45+abcdef0", 1, 2, 3, 45),
        ("10.20.30-preview.999999+0123456", 10, 20, 30, 999_999),
    ];
    for (text, major, minor, patch, count) in cases {
        let parsed = PreviewVersion::parse(text)?;
        assert_eq!(parsed.to_string(), text);
        assert_eq!(
            parsed.base(),
            &Version {
                major,
                minor,
                patch
            }
        );
        assert_eq!(parsed.count(), count);
    }
    Ok(())
}

#[test]
fn parse_refuses_malformed_preview_versions() {
    let refusals = [
        "",
        "1.2.3",
        "1.2.3-preview.0+abcdef0",
        "1.2.3-preview.01+abcdef0",
        "1.2.3-preview.4+ABCDEF0",
        "1.2.3-preview.4+abcdef",
        "1.2.3-preview.4+abcdef01",
        "1.2-preview.4+abcdef0",
        "01.2.3-preview.4+abcdef0",
        "1.2.3-preview.+abcdef0",
        "1.2.3-preview.4+abcdef0\n",
    ];
    for text in refusals {
        let err = PreviewVersion::parse(text).expect_err(text);
        assert_eq!(
            err.to_string(),
            format!("preview version {text:?} must look like 1.2.3-preview.45+abcdef0")
        );
    }
}

#[test]
fn new_round_trips_and_refuses_zero_count_or_non_canonical_commit()
-> Result<(), PreviewVersionError> {
    let base = Version {
        major: 1,
        minor: 2,
        patch: 3,
    };
    let created = PreviewVersion::new(base, 45, FULL_COMMIT)?;
    assert_eq!(created.to_string(), "1.2.3-preview.45+abcdef0");
    assert_eq!(PreviewVersion::parse(&created.to_string())?, created);
    assert_eq!(created.base(), &base);
    assert_eq!(created.count(), 45);

    assert!(PreviewVersion::new(base, 0, FULL_COMMIT).is_err());
    assert!(PreviewVersion::new(base, 1, "abcdef0").is_err());
    assert!(PreviewVersion::new(base, 1, &FULL_COMMIT.to_uppercase()).is_err());
    assert!(PreviewVersion::new(base, 1, &format!("{FULL_COMMIT}0")).is_err());
    Ok(())
}

#[test]
fn is_of_requires_forty_lowercase_hex_digits_with_matching_prefix()
-> Result<(), PreviewVersionError> {
    let base = Version {
        major: 1,
        minor: 2,
        patch: 3,
    };
    let version = PreviewVersion::new(base, 4, FULL_COMMIT)?;
    assert!(version.is_of(FULL_COMMIT));
    assert!(version.is_of("abcdef0fffffffffffffffffffffffffffffffff"));
    assert!(!version.is_of("abcdef1123456789abcdef0123456789abcdef01"));
    assert!(!version.is_of("abcdef0"));
    assert!(!version.is_of(&FULL_COMMIT.to_uppercase()));
    assert!(!version.is_of(&format!("{FULL_COMMIT}0")));
    Ok(())
}

#[test]
fn order_key_sorts_by_base_version_then_numeric_count() -> Result<(), PreviewVersionError> {
    let ninth = PreviewVersion::parse("1.2.3-preview.9+abcdef0")?;
    let tenth = PreviewVersion::parse("1.2.3-preview.10+0000000")?;
    let patch_nine = PreviewVersion::parse("1.2.9-preview.1+abcdef0")?;
    let minor_three = PreviewVersion::parse("1.3.0-preview.1+0000000")?;

    assert!(ninth.order_key() < tenth.order_key());
    assert!(patch_nine.order_key() < minor_three.order_key());
    assert!(tenth.order_key() < patch_nine.order_key());
    Ok(())
}
